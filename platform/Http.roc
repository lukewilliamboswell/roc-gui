import engine.EngineHost
import Clock
import Effect
import FileInternal
import HttpInternal
import ServiceWire

## HTTP requests and file uploads through macOS's native networking stack.
## The app lists each origin in `Grants.http`.
Http := [].{

	## Cache behavior selected for an HTTP request.
	Cache : ServiceWire.Cache

	## Credential policy carried by an HTTP request.
	Credentials : ServiceWire.Credentials

	## The HTTP request method, validated as an HTTP token.
	Method : ServiceWire.Method

	## The method of a request that sends a file: any but `GET` and `HEAD`, which have no body.
	UploadMethod : ServiceWire.UploadMethod

	## Configure an HTTP request. Method literals are checked and timeouts are per request.
	## A response with a body of more than `max_bytes`, 16 MiB unless you say otherwise, is `TooLarge`.
	HttpProps := {
		url : Str,
		method : Method ?? "GET",
		headers : List((Str, Str)) ?? [],
		body : Str ?? "",
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		cache : Cache ?? Default,
		credentials : Credentials ?? SameOrigin,
		max_bytes : U64 ?? 16_777_216,
	}

	## Configure a request that sends a file. `Content-Type` is the file's type, unless `headers` names one.
	UploadProps := {
		url : Str,
		method : UploadMethod ?? "POST",
		headers : List((Str, Str)) ?? [],
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		credentials : Credentials ?? SameOrigin,
		max_bytes : U64 ?? 16_777_216,
	}

	## An HTTP response: its status, its headers, and its body in a file. A worker job reads
	## the file. It is on the disk until the app lets go of it.
	Response : HttpInternal.Response

	## Why there is no response. A response with any status is no failure.
	HttpFailure : HttpInternal.HttpFailure

	## Send an HTTP request. The app classifies every returned status.
	http : HttpProps -> Effect.Ask(Response, HttpFailure)
	http = |HttpProps.({ method, url, headers, body, timeout, cache, credentials, max_bytes })| {
		head = ServiceWire.request_head({ method: method.text(), url, headers })
		http_ask(1, [], ServiceWire.put_str(head, body), { timeout, cache, credentials, max_bytes })
	}

	## Send a file, or a part of one, as the body of an HTTP request. The app never has the bytes.
	## A change to the file while it is sent doesn't reach the server. One before that is `FileUnreadable`.
	## `max_bytes` is for the answer, as in `http`.
	upload : FileInternal.File, UploadProps -> Effect.Ask(Response, HttpFailure)
	upload = |file, UploadProps.({ method, url, headers, timeout, credentials, max_bytes })| {
		head = ServiceWire.request_head({ method: method.text(), url, headers })
		{ handle, start, len } = FileInternal.file_range(file)
		http_ask(12, [handle], ServiceWire.put_u64(ServiceWire.put_u64(head, start), len), { timeout, cache: Default, credentials, max_bytes })
	}
}

http_ask : U16, List(EngineHost.HostHandle), List(U8), { timeout : [Unlimited, Ms(Clock.Milliseconds)], cache : ServiceWire.Cache, credentials : ServiceWire.Credentials, max_bytes : U64 } -> Effect.Ask(HttpInternal.Response, HttpInternal.HttpFailure)
http_ask = |kind, handles, request, policy| Effect.ask(
	{
		kind,
		payload: ServiceWire.request_policy(request, policy),
		handles,
		policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShotWithProgress, exclusive: 0 },
		local_refusal: None,
	},
	HttpInternal.http_answer,
)

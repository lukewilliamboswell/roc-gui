import engine.EngineHost
import Clock
import Effect
import FileInternal
import HttpInternal
import ServiceWire

## HTTP requests and file uploads.
## The app lists each origin in `Grants.http`.
Http := [].{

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
		max_bytes : U64 ?? 16_777_216,
	}

	## Configure a request that sends a file. `Content-Type` is the file's type, unless `headers` names one.
	UploadProps := {
		url : Str,
		method : UploadMethod ?? "POST",
		headers : List((Str, Str)) ?? [],
		timeout : [Unlimited, Ms(Clock.Milliseconds)] ?? Unlimited,
		max_bytes : U64 ?? 16_777_216,
	}

	## An HTTP response: its status, its headers, and its body in a file. A worker job reads
	## the file. It is on the disk until the app lets go of it.
	Response : HttpInternal.Response

	## Why there is no response. A response with any status is no failure.
	HttpFailure : HttpInternal.HttpFailure

	## Send an HTTP request. Any HTTP status code (including 4xx/5xx) is returned
	## as `Ok(Response)`; only transport, policy, or size failures return `Err`.
	##
	## Same-origin redirects are followed automatically. Redirects to another
	## origin listed in `Grants.http` return the 3xx response so the app can
	## decide whether to follow. Redirects to ungranted origins fail with
	## `NotGranted`. The host stores no cookies and keeps no HTTP cache.
	##
	## In a browser, `fetch` follows redirects to any granted origin without
	## exposing the target URL. To avoid leaking custom headers across origins,
	## requests with custom `headers` disable redirects in browsers and return
	## `Unavailable` on redirect.
	http : HttpProps -> Effect.Ask(Response, HttpFailure)
	http = |HttpProps.({ method, url, headers, body, timeout, max_bytes })| {
		head = ServiceWire.request_head({ method: method.text(), url, headers })
		http_ask(1, [], ServiceWire.put_str(head, body), { timeout, max_bytes })
	}

	## Stream a file or slice as the HTTP request body without loading it into UI
	## memory. Returns `FileUnreadable` if the file changes before or during the
	## upload. `max_bytes` caps the response body just as in `http`.
	upload : FileInternal.File, UploadProps -> Effect.Ask(Response, HttpFailure)
	upload = |file, UploadProps.({ method, url, headers, timeout, max_bytes })| {
		head = ServiceWire.request_head({ method: method.text(), url, headers })
		{ handle, start, len } = FileInternal.file_range(file)
		http_ask(12, [handle], ServiceWire.put_u64(ServiceWire.put_u64(head, start), len), { timeout, max_bytes })
	}
}

http_ask : U16, List(EngineHost.HostHandle), List(U8), { timeout : [Unlimited, Ms(Clock.Milliseconds)], max_bytes : U64 } -> Effect.Ask(HttpInternal.Response, HttpInternal.HttpFailure)
http_ask = |kind, handles, request, policy| EngineHost.service_ask(
	{
		kind,
		payload: ServiceWire.request_policy(request, policy),
		handles,
		policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShotWithProgress, exclusive: 0 },
		local_refusal: None,
	},
	HttpInternal.http_answer,
)

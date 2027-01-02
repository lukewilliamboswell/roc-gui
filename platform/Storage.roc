import engine.EngineHost
import Effect
import ServiceWire

## Small key-value preferences that stay between launches (`Local`) or until the
## app ends (`Session`). An app declares each key before it starts. A value has at most
## 1 MiB (1,048,576 bytes of UTF-8). To write a key that is not declared, or a longer value,
## is a mistake in the app and stops it.
Storage := [].{

	## Which store a write or removal targets.
	Scope : [Local, Session]

	## Read a local storage value, distinguishing empty text from an absent key.
	local_get : Str -> Effect.Ask(Str, [Missing, Refused])
	local_get = |key| read_key(2, key)

	## Read a session storage value, distinguishing empty text from an absent key.
	session_get : Str -> Effect.Ask(Str, [Missing, Refused])
	session_get = |key| read_key(17, key)

	## Set a key in local or session storage.
	set : Scope, { key : Str, value : Str } -> Effect.Command
	set = |store, { key, value }| EngineHost.service_command({ kind: if (store == Local) 102 else 104, payload: ServiceWire.put_str(ServiceWire.put_str([], key), value), handles: [] })

	## Remove a key from local or session storage.
	remove : Scope, Str -> Effect.Command
	remove = |store, key| EngineHost.service_command({ kind: if (store == Local) 103 else 105, payload: ServiceWire.put_str([], key), handles: [] })

	## Convenience: write a key in local storage.
	local_set : { key : Str, value : Str } -> Effect.Command
	local_set = |pair| Storage.set(Local, pair)

	## Convenience: remove a key from local storage.
	local_remove : Str -> Effect.Command
	local_remove = |key| Storage.remove(Local, key)

	## Convenience: write a key in session storage.
	session_set : { key : Str, value : Str } -> Effect.Command
	session_set = |pair| Storage.set(Session, pair)

	## Convenience: remove a key from session storage.
	session_remove : Str -> Effect.Command
	session_remove = |key| Storage.remove(Session, key)
}

read_key : U16, Str -> Effect.Ask(Str, [Missing, Refused])
read_key = |kind, key| EngineHost.service_ask(
	{
		kind,
		payload: ServiceWire.put_str([], key),
		handles: [],
		policy: { dispose: Keep, supersede: Cancel, keep_current: Allow, delivery: OneShot, exclusive: 0 },
		local_refusal: None,
	},
	read_storage,
)

read_storage : EngineHost.ServiceOutcome -> Try(Str, [Missing, Refused])
read_storage = |result| match result {
	Answered({ tag: 3, payload, handles: [] }) => Ok(read_text(payload))
	Answered({ tag: 4, payload: [], handles: [] }) => Err(Missing)
	Refused => Err(Refused)
	_ => crash "contract: invalid storage service result"
}

read_text : List(U8) -> Str
read_text = |bytes| Str.from_utf8(bytes) ?? crash "contract: the service result is not UTF-8"

## A present empty string and a missing key have distinct results.
expect {
	[
		read_storage(Answered({ tag: 3, payload: [], handles: [] })),
		read_storage(Answered({ tag: 4, payload: [], handles: [] })),
		read_storage(Refused),
	] == [Ok(""), Err(Missing), Err(Refused)]
}

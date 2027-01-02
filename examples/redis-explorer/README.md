# Redis Explorer

A read-only browser for a local Redis server that searches keys by substring or
pattern and inspects individual values. It sends only read commands, does not
support password authentication, and caps displayed values at 1,000 items or
64 KB.

Built with `Tea` because the filter, returned key list, and selected value
update together, with newer searches cancelling older ones. Requires
`Grants.tcp` for `127.0.0.1:6379`, `Grants.workers` (each query runs in a
worker job with its own connection), and `Grants.clipboard` to copy key names.
To connect to another host, edit `host` and `port` in `Redis.roc`.

```sh
gui dev examples/redis-explorer
gui test examples/redis-explorer
```

Shortcuts: `Ctrl+F` focuses the key filter, `Enter` or `Ctrl+R` searches keys,
arrow keys move through results, and `Escape` cancels an in-flight query. The
specifications start `fixture/server.py` as a mock Redis server.

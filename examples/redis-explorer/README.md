# Redis Explorer

Looks into the Redis on this machine: its keys, by part of a name or by pattern,
and the value of one of them. It sends only commands that read.

- **Frontend**: Tea. A search, the keys that came and the value of the chosen one
  change together, and a newer question takes the place of an older one.
- **Grants**: `tcp` for one address, `127.0.0.1:6379`; `workers`, where each question
  is a job with a connection of its own; and `clipboard`, to copy a key's name. To look
  into another server, change `host` and `port` in `Redis.roc`.
- **Keys**: Ctrl+F goes to the name, Enter or Ctrl+R looks for keys, the arrows move
  through them and Escape stops waiting.

It has no password to give, and shows the first 1,000 items or 64 KB of a value.

```sh
gui dev examples/redis-explorer
gui test examples/redis-explorer
```

The specifications start `fixture/server.py` in place of a Redis.

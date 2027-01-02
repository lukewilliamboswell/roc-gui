"""A small Redis for the specifications: it knows the reading commands that the
example sends, and a few values. It prints its port and ends with its input.

An argument chooses what it is: a number of further keys, or
  locked   it wants a password
  other    it speaks another protocol
  slow     it never answers a SCAN for "slow", nor a read of "session:slow"
  gone     nothing listens on the port that it prints
"""

import fnmatch
import socket
import socketserver
import sys
import threading
import time

KIND = sys.argv[1] if len(sys.argv) > 1 else "0"

VALUES = {
    "greeting": ("string", "Hello from Redis\nand a second line"),
    "profile:ada": ("hash", ["name", "Ada Lovelace", "role", "Engineer"]),
    "queue:mail": ("list", [f"letter {n}" for n in range(1, 2501)]),
    "roles": ("set", ["admin", "editor", "viewer"]),
    "scores": ("zset", ["ada", "98.5", "grace", "99"]),
    "events": ("stream", [["1700000000000-0", ["kind", "login", "who", "ada"]], ["1700000000001-0", ["kind", "logout"]]]),
    "sketch": ("vectorset", []),
    "session:7": ("string", "Grace"),
    "session:slow": ("string", "late"),
}
EXTRA = [f"visit:{n:06}" for n in range(int(KIND) if KIND.isdigit() else 0)]
KEYS = list(VALUES) + EXTRA


def reply(value):
    if isinstance(value, int):
        return b":%d\r\n" % value
    if isinstance(value, list):
        return b"*%d\r\n" % len(value) + b"".join(map(reply, value))
    data = value.encode()
    return b"$%d\r\n%s\r\n" % (len(data), data)


def answer(name, args):
    if KIND == "locked":
        return b"-NOAUTH Authentication required.\r\n"
    if name == "DBSIZE":
        return reply(len(KEYS))
    if name == "SCAN":
        start, pattern, count = int(args[0]), args[2], int(args[4])
        if KIND == "slow" and "slow" in pattern:
            threading.Event().wait()
        page = [key for key in KEYS[start : start + count] if fnmatch.fnmatchcase(key, pattern)]
        # Redis may give a key twice.
        following = start + count if start + count < len(KEYS) else 0
        return reply([str(following), page + page[:1]])
    key = args[0]
    if KIND == "slow" and key == "session:slow":
        threading.Event().wait()
    kind, value = VALUES.get(key, ("string", f"the value of {key}") if key in KEYS else ("none", ""))
    if name == "TYPE":
        return f"+{kind}\r\n".encode()
    if name == "PTTL":
        return reply(3_600_000 * 3 if key == "session:7" else -1)
    if name in ("STRLEN", "LLEN", "SCARD", "XLEN"):
        return reply(len(value))
    if name in ("HLEN", "ZCARD"):
        return reply(len(value) // 2)
    if name in ("GETRANGE", "LRANGE"):
        return reply(value[int(args[1]) : int(args[2]) + 1])
    if name in ("SSCAN", "HSCAN"):
        return reply(["0", value])
    if name in ("ZRANGE", "XRANGE"):
        return reply(value)
    return b"-ERR unknown command\r\n"


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        try:
            if KIND == "other":
                self.rfile.readline()
                self.wfile.write(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                return
            # A server is never as fast as the page, which draws that it waits.
            time.sleep(0.1)
            while line := self.rfile.readline():
                parts = []
                for _ in range(int(line[1:])):
                    size = int(self.rfile.readline()[1:])
                    parts.append(self.rfile.read(size + 2)[:-2].decode())
                self.wfile.write(answer(parts[0], parts[1:]))
        except ConnectionError:
            pass


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True


if KIND == "gone":
    with socket.create_server(("127.0.0.1", 0)) as closed:
        port = closed.getsockname()[1]
    print(port, flush=True)
    sys.stdin.read()
else:
    with Server(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        print(server.server_address[1], flush=True)
        sys.stdin.read()

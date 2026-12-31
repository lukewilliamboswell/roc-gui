#!/usr/bin/env python3
"""Use a release's `gui` as someone without a checkout does:

    python3 scripts/test_gui.py DIST VERSION TARGET

It takes the tool out of its archive, has two applications name the
release's platform by URL, and runs the tool on them from a directory that has
nothing else. The bundle is served from this machine, as it is not published.
"""
import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import threading

from build_gui import ROOT, archive_name

LOOK = '(test "it draws"\n  (steps\n    (expect-visible (text "0"))\n    (screenshot "first")))\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    parser.add_argument("version")
    parser.add_argument("target")
    args = parser.parse_args()
    dist = args.dist.resolve()
    [bundle] = dist.glob("*.tar.zst")
    server = ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=dist))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as made:
        run(Path(made).resolve(), dist, args.version, args.target, f"http://127.0.0.1:{server.server_port}/{bundle.name}")
    server.shutdown()


def run(made, dist, version, target, url):
    tool, work = made / "tool", made / "work"
    with tarfile.open(dist / archive_name(version, target)) as archive:
        archive.extractall(tool, filter="data")
    work.mkdir()
    # One specification runs both of them and compares what they show.
    for name in ("counter-tea", "counter-signals"):
        shutil.copytree(ROOT / "examples" / name, work / name, ignore=shutil.ignore_patterns(".gui"))
        source = work / name / "main.roc"
        text = source.read_text(encoding="utf-8")
        assert text.count("../../platform/main.roc") == 1
        source.write_text(text.replace("../../platform/main.roc", url), encoding="utf-8", newline="\n")
    (work / "counter-tea/specs/look.scm").write_text(LOOK, encoding="utf-8", newline="\n")
    program = tool / ("gui.exe" if target == "x64mingw" else "gui")

    def gui(*given, says):
        print("gui", *given, flush=True)
        ended = subprocess.run([program, *given], cwd=work, stdin=subprocess.DEVNULL, capture_output=True, timeout=900)
        said = (ended.stdout + ended.stderr).decode()
        if ended.returncode or says not in said:
            raise SystemExit(f"it exited with {ended.returncode} and did not say {says!r}:\n{said}")

    gui("version", says=f"gui {version}, of the roc-gui {version} release")
    gui("help", says="gui test [APP …]")
    gui("test", "counter-tea", says="0 failed")
    [picture] = (work / ".gui/shots").rglob("first.png")
    assert picture.read_bytes().startswith(b"\x89PNG"), "the screenshot is not a PNG file"
    gui("build", "counter-tea", "--output", "made", says="made")
    gui("observe", "record", "counter-tea", "--spec", "growth", says="growth@64")
    captures = [f".gui/captures/1/counter-tea/growth@{size}.db" for size in (4, 16, 64)]
    gui("observe", "query", captures[0], says="turns")
    gui("observe", "query", captures[0], "turns", says="event")
    gui("observe", "compare", *captures[:2], says="turns")
    gui("observe", "growth", *captures, says="turns")


if __name__ == "__main__":
    main()

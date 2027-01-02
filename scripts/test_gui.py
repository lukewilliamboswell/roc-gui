#!/usr/bin/env python3
"""Use a release's `gui` as someone without a checkout does:

    python3 scripts/test_gui.py DIST VERSION

It installs the tool with `roc install`, has two applications name the
release's platform by URL, and runs the tool on them from a directory that has
nothing else. The bundles are served from this machine, as they are not
published, and the tool goes to a home directory of its own.
"""
import argparse
import os
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

from build_gui import ROOT, prefix

LOOK = '(test "it draws"\n  (steps\n    (expect-visible (text "0"))\n    (screenshot "first")))\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    parser.add_argument("version")
    args = parser.parse_args()
    dist = args.dist.resolve()
    [tool] = dist.glob(prefix(args.version) + "*.tar.zst")
    [bundle] = set(dist.glob("*.tar.zst")) - {tool}
    server = ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=dist))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as made:
        served = f"http://127.0.0.1:{server.server_port}"
        run(Path(made).resolve(), args.version, f"{served}/{tool.name}", f"{served}/{bundle.name}")
    server.shutdown()


def install(home, tool):
    """Install the tool in a home of its own, and answer the environment that has it."""
    home.mkdir()
    # Where Roc keeps what it installs, on each system.
    environment = {**os.environ, "HOME": str(home), "USERPROFILE": str(home), "APPDATA": str(home), "LOCALAPPDATA": str(home)}
    for name in ("XDG_CACHE_HOME", "XDG_DATA_HOME", "ROC_CACHE_DIR"):
        environment.pop(name, None)
    subprocess.run(["roc", "install", "gui", tool], cwd=home, env=environment, check=True, timeout=900)
    assert any(home.rglob("*")), "the tool went somewhere else than to the test's own home"
    return environment


def run(made, version, tool, url):
    environment, work = install(made / "home", tool), made / "work"
    work.mkdir()
    # One specification runs both of them and compares what they show.
    for name in ("counter-tea", "counter-signals"):
        shutil.copytree(ROOT / "examples" / name, work / name, ignore=shutil.ignore_patterns(".gui"))
        source = work / name / "main.roc"
        text = source.read_text(encoding="utf-8")
        assert text.count("../../platform/main.roc") == 1
        source.write_text(text.replace("../../platform/main.roc", url), encoding="utf-8", newline="\n")
    (work / "counter-tea/specs/look.scm").write_text(LOOK, encoding="utf-8", newline="\n")

    def gui(*given, says):
        print("gui", *given, flush=True)
        ended = subprocess.run(["roc", "run", "gui", *given], cwd=work, env=environment, stdin=subprocess.DEVNULL, capture_output=True, timeout=900)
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

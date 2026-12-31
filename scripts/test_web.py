#!/usr/bin/env python3
"""Make a web page as someone with only a release does:

    CHROME=CHROMIUM python3 scripts/test_web.py DIST VERSION GUI

GUI is the release's `gui`. An application that names the platform by URL is
built into the unpacked roc-gui-web-VERSION.zip, and Chromium drives the page.
The bundle is served from this machine, as it is not published.
"""
import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("dist", type=Path)
    parser.add_argument("version")
    parser.add_argument("gui", type=Path)
    args = parser.parse_args()
    if not os.environ.get("CHROME"):
        parser.error("CHROME must name a Chromium")
    dist = args.dist.resolve()
    [bundle] = [path for path in dist.glob("*.tar.zst") if not path.name.startswith("gui-")]
    server = ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=dist))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as made:
        work = Path(made).resolve()
        shutil.copytree(ROOT / "examples/counter-tea", work / "counter-tea", ignore=shutil.ignore_patterns(".gui"))
        source = work / "counter-tea/main.roc"
        text = source.read_text(encoding="utf-8")
        assert text.count("../../platform/main.roc") == 1
        source.write_text(text.replace("../../platform/main.roc", f"http://127.0.0.1:{server.server_port}/{bundle.name}"),
                          encoding="utf-8")
        with zipfile.ZipFile(dist / f"roc-gui-web-{args.version}.zip") as archive:
            archive.extractall(work / "site")
        subprocess.run([args.gui.resolve(), "build", "counter-tea", "--web", "site"], cwd=work, check=True, timeout=900)
        subprocess.run(["node", ROOT / "web/check.mjs", work / "site"], check=True, timeout=600)
    server.shutdown()


if __name__ == "__main__":
    main()

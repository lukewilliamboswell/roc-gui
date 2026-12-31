"""`gui build --web` changes only what a build owns: the page's module, list and assets."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
PAGE = ("index.html", "page.mjs", "app.mjs", "assets.mjs", "edges.mjs", "jobs.mjs", "job.mjs", "host.js", "host_bg.wasm")
# It stands in for the compiler, which `--web` asks for a module of WebAssembly.
COMPILER = """#!/bin/sh
case " $* " in *" --target=wasm32 "*) ;; *) exit 1 ;; esac
for word; do case $word in --output=*) printf module > "${word#--output=}" ;; esac; done
"""


@unittest.skipIf(os.name == "nt" or not shutil.which("roc"), "needs roc and a POSIX shell")
class WebBuildTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name).resolve()
        self.compiler = self.folder / "compiler"
        self.compiler.write_text(COMPILER)
        self.compiler.chmod(0o755)

    def app(self, name):
        (self.folder / name / "assets/a").mkdir(parents=True)
        (self.folder / name / "main.roc").write_text("")
        for file in ("kept.txt", "a/b.txt", "a-b.txt"):
            (self.folder / name / "assets" / file).write_text(file)

    def page(self, name):
        (self.folder / name).mkdir(parents=True, exist_ok=True)
        for file in PAGE:
            (self.folder / name / file).write_text("")

    def build(self, app, site):
        ended = subprocess.run(["roc", ROOT / "cli/main.roc", "build", app, "--web", site], cwd=self.folder,
                               env=dict(os.environ, ROC=str(self.compiler)), capture_output=True, text=True)
        return ended.returncode, ended.stdout + ended.stderr

    def test_a_page_in_the_place_of_the_applications_assets_is_refused(self):
        self.app("app")
        self.app("site/assets/app")
        (self.folder / "link").symlink_to("app")
        (self.folder / "linked").mkdir()
        (self.folder / "linked/assets").symlink_to(self.folder / "app/assets")
        for app, site in (("app", "app"), ("app", "app/assets/site"), ("app", "link"), ("link/main.roc", "app"),
                          ("app", "linked"), ("site/assets/app", "site")):
            with self.subTest(app=app, site=site):
                self.page(site)
                status, said = self.build(app, site)
                self.assertEqual(status, 2, said)
                self.assertIn("name another folder", said)
                self.assertEqual((self.folder / "app/assets/kept.txt").read_text(), "kept.txt")
                self.assertFalse((self.folder / site / "app.wasm").exists())

    def test_a_folder_without_the_files_of_a_page_is_refused(self):
        self.app("app")
        status, said = self.build("app", "nowhere")
        self.assertEqual(status, 2, said)
        self.assertIn("unpack roc-gui-web-VERSION.zip", said)

    def test_the_assets_take_the_place_of_the_last_ones(self):
        self.app("app")
        self.page("app/site")
        (self.folder / "app/site/assets").mkdir()
        (self.folder / "app/site/assets/old.txt").write_text("old")
        status, said = self.build("app", "app/site")
        self.assertEqual(status, 0, said)
        site = self.folder / "app/site"
        self.assertEqual((site / "app.wasm").read_text(), "module")
        self.assertEqual(json.loads((site / "assets.json").read_text()), ["a-b.txt", "a/b.txt", "kept.txt"])
        shipped = sorted(path.relative_to(site / "assets").as_posix() for path in (site / "assets").rglob("*") if path.is_file())
        self.assertEqual(shipped, ["a-b.txt", "a/b.txt", "kept.txt"])

    def test_an_asset_that_is_a_link_is_refused_before_anything_changes(self):
        self.app("app")
        self.page("site")
        (self.folder / "app/assets/link").symlink_to("kept.txt")
        status, said = self.build("app", "site")
        self.assertEqual(status, 2, said)
        self.assertIn("the asset link is a link", said)
        self.assertFalse((self.folder / "site/app.wasm").exists())


if __name__ == "__main__":
    unittest.main()

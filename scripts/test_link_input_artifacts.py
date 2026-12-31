"""A linker-input release holds complete components, and its lock names it."""

import json
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from dependency_archive import write_archive, digest
from dependency_artifacts import unpack_verified
import link_input_artifacts as links

SOURCE = {"repository": links.REPOSITORY, "sha": "a" * 40, "ref": "refs/heads/change",
          "workflow": links.REPOSITORY + "/.github/workflows/link-inputs.yml", "input_fingerprint": "f" * 64}


def component(name, target):
    """A component's manifest and its files, each complete."""
    manifest = {"schema_version": 1, "name": name, "target": target}
    files = {}
    if name in links.LINUX_FILES:
        files = {path: b"source" for path in links.nix_source_inventory(name)}
        manifest.update(schema_version=4, version="test", build={
            "builder_derivation": "/nix/store/" + "a" * 32 + "-builder.drv",
            "nixpkgs_revision": "b" * 40, "nixpkgs_nar_hash": "sha256-" + "A" * 43 + "=",
            "nixpkgs_pin_sha256": digest(b"source"), "nix_recipe_sha256": digest(b"source")})
    elif name == "windows-gnu-runtime":
        recipe = "dependencies/windows-gnu-runtime.json"
        files = {f"sources/{name}/{recipe}": b"recipe"}
        manifest.update(schema_version=3, source={"native_toolchain": {"sha256": "c" * 64}},
                        build={"builder_kind": "native-windows-zig", "toolchain_sha256": "c" * 64,
                               "recipe_sha256": digest(b"recipe"),
                               "reproduction_sha256": {recipe: digest(b"recipe")}})
    for path in links._expected_files(manifest):
        files.setdefault(path, path.encode())
    return manifest, files


class LinkInputArtifactsTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_composes_target_archives_and_a_content_manifest(self):
        for name, target in sum((list(value) for value in links.COMPONENTS.values()), []):
            write_archive(self.root / f"{name}-{target}.tar", *component(name, target))
        resource = self.root / "roc-gui.res"
        resource.write_bytes(b"resource")
        with patch.object(links, "source_fingerprint", return_value="f" * 64):
            manifest = links.compose(self.root, self.root / "release", resource, source=SOURCE)
        self.assertEqual(set(manifest["assets"]), set(links.TARGETS))
        windows = self.root / "windows"
        unpack_verified(self.root / "release/link-inputs-x64mingw.tar", {"name": "link-inputs", "target": "x64mingw"}, windows)
        self.assertEqual((windows / "targets/x64mingw/roc-gui.res").read_bytes(), b"resource")
        self.assertTrue(any((windows / "licenses/link-inputs/windows-gnu-runtime").iterdir()))
        mac = self.root / "mac"
        unpack_verified(self.root / "release/link-inputs-arm64mac.tar", {"name": "link-inputs", "target": "arm64mac"}, mac)
        self.assertTrue((mac / "targets/arm64mac/macos-sysroot/usr/lib/libSystem.tbd").is_file())

    def test_every_library_notice_and_source_is_required(self):
        for name, target in sum((list(value) for value in links.COMPONENTS.values()), []):
            manifest, files = component(name, target)
            # The native manifests bind these to their own hash.
            bound = {path for path in files if path.endswith((".nix", "windows-gnu-runtime.json"))}
            for missing in [None, "extra", *sorted(set(files) - bound)]:
                with self.subTest(component=name, missing=missing):
                    payload = {path: data for path, data in files.items() if path != missing}
                    if missing == "extra":
                        payload[f"targets/{target}/unexpected.a"] = b"library"
                    archive = write_archive(self.root / "component.tar", manifest, payload)
                    tree = self.root / f"{name}-tree"
                    if missing is None:
                        links.unpack_component(archive, name, target, tree)
                    else:
                        with self.assertRaisesRegex(ValueError, "incomplete or unexpected"):
                            links.unpack_component(archive, name, target, tree)
                    archive.unlink()
                    subprocess.run(["rm", "-rf", str(tree)], check=True)

    def test_fingerprint_covers_committed_producer_inputs(self):
        for relative in ("scripts/dependency_artifacts.py", "docs/index.adoc"):
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("reviewed")
        subprocess.run(["git", "init", "--quiet"], cwd=self.root, check=True)
        subprocess.run(["git", "add", "."], cwd=self.root, check=True)
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "fixture"], cwd=self.root, check=True)
        before = links.source_fingerprint(self.root)
        (self.root / "docs/index.adoc").write_text("changed")
        self.assertEqual(links.source_fingerprint(self.root), before)
        (self.root / "scripts/dependency_artifacts.py").write_text("changed")
        with self.assertRaises(links.UncommittedLinkInputs):
            links.source_fingerprint(self.root)

    def test_every_named_producer_input_exists(self):
        self.assertEqual([path for path in links.SOURCE_PATHS if not (links.ROOT / path).exists()], [])

    def test_a_lock_names_every_target_and_only_a_publisher_needs_it_current(self):
        path = self.root / "link-inputs.lock.json"
        lock = {"kind": "roc-gui-link-inputs", "repository": links.REPOSITORY,
                "release": "link-inputs-sha256-" + "a" * 64,
                "manifest": {"asset": "build-input-release.json", "sha256": "b" * 64}, "source": SOURCE,
                "targets": {target: {"asset": f"link-inputs-{target}.tar", "sha256": "c" * 64, "size": 1}
                            for target in links.TARGETS}}
        path.write_text(json.dumps(lock))
        with patch.object(links, "source_fingerprint", return_value="f" * 64):
            self.assertEqual(links.require_current(path), lock)
        with patch.object(links, "source_fingerprint", return_value="e" * 64):
            self.assertEqual(links.read_lock(path), lock)
            with self.assertRaisesRegex(links.StaleLinkInputs, "stale"):
                links.require_current(path)
        for field, value in (("release", "latest"), ("repository", "elsewhere/roc-gui"),
                             ("source", dict(SOURCE, sha="main")), ("source", dict(SOURCE, ref="refs/tags/1")),
                             ("targets", {key: lock["targets"][key] for key in ("arm64mac", "x64mingw")}),
                             ("targets", {key: dict(value, asset="../other.tar") for key, value in lock["targets"].items()})):
            with self.subTest(field=field, value=value):
                path.write_text(json.dumps(dict(lock, **{field: value})))
                with self.assertRaisesRegex(ValueError, "invalid unified"):
                    links.read_lock(path)

    def test_the_committed_lock_is_valid(self):
        links.read_lock()


if __name__ == "__main__":
    unittest.main()

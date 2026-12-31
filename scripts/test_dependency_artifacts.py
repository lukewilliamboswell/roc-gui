"""Dependency admission rejects untrusted identities and partial archives."""

import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dependency_artifacts as deps
from dependency_archive import write_archive


class DependencyTests(unittest.TestCase):
    def test_corresponding_sources_must_belong_to_the_dependency(self):
        for index, name in enumerate(("sources/macos-interfaces/source.tar.xz", "sources/unwind/source.tar.xz",
                                      "sources/macos-interfaces-other/source.tar.xz")):
            with self.subTest(name=name):
                archive = write_archive(self.root / f"source-{index}.tar", {
                    "schema_version": 1, "name": "macos-interfaces", "target": "macos-sysroot",
                }, {name: b"opaque source archive bytes"})
                destination = self.root / f"source-{index}"
                if index == 0:
                    deps.unpack_verified(archive, self.entry, destination)
                    self.assertEqual((destination / name).read_bytes(), b"opaque source archive bytes")
                else:
                    with self.assertRaisesRegex(ValueError, "outside its target, license, or source"):
                        deps.unpack_verified(archive, self.entry, destination)
                    self.assertFalse(destination.exists())

    def test_nix_manifest_requires_provenance_and_retains_inventory_checks(self):
        build = {"builder_derivation": "/nix/store/" + "a" * 32 + "-builder.drv",
                 "nixpkgs_revision": "b" * 40, "nixpkgs_nar_hash": "sha256-" + "A" * 43 + "=",
                 "nixpkgs_pin_sha256": hashlib.sha256(b"lock").hexdigest(),
                 "nix_recipe_sha256": hashlib.sha256(b"recipe").hexdigest()}
        entry = {"name": "xkbcommon", "target": "x64glibc"}
        for index, change in enumerate(({}, {"builder_image": "legacy"},
                                        {"builder_derivation": "unlocked"}, {"nixpkgs_revision": "latest"})):
            archive = write_archive(self.root / f"nix-{index}.tar", {
                "schema_version": 4, **entry, "build": dict(build, **change),
            }, {"targets/x64glibc/libxkbcommon.so": b"interface",
                "sources/xkbcommon/dependencies/nixpkgs-pin.nix": b"lock",
                "sources/xkbcommon/dependencies/linux/default.nix": b"recipe"})
            destination = self.root / f"nix-{index}"
            if index == 0:
                deps.unpack_verified(archive, entry, destination)
            else:
                with self.assertRaisesRegex(ValueError, "Nix dependency provenance"):
                    deps.unpack_verified(archive, entry, destination)
                self.assertFalse(destination.exists())

    def test_nix_manifest_schema_4_is_bound_to_the_nixpkgs_pin(self):
        build = {"builder_derivation": "/nix/store/" + "a" * 32 + "-builder.drv",
                 "nixpkgs_revision": "b" * 40, "nixpkgs_nar_hash": "sha256-" + "A" * 43 + "=",
                 "nixpkgs_pin_sha256": hashlib.sha256(b"pin").hexdigest(),
                 "nix_recipe_sha256": hashlib.sha256(b"recipe").hexdigest()}
        entry = {"name": "xkbcommon", "target": "x64glibc"}
        lock_bound = {key: value for key, value in build.items() if key != "nixpkgs_pin_sha256"}
        lock_bound["blueprint_lock_sha256"] = hashlib.sha256(b"lock").hexdigest()
        for index, provenance in enumerate((build, lock_bound, dict(build, nixpkgs_pin_sha256="c" * 64))):
            archive = write_archive(self.root / f"pin-{index}.tar", {
                "schema_version": 4, **entry, "build": provenance,
            }, {"targets/x64glibc/libxkbcommon.so": b"interface",
                "sources/xkbcommon/dependencies/nixpkgs-pin.nix": b"pin",
                "sources/xkbcommon/dependencies/linux/default.nix": b"recipe"})
            destination = self.root / f"pin-{index}"
            if index == 0:
                deps.unpack_verified(archive, entry, destination)
            else:
                with self.assertRaisesRegex(ValueError, "Nix dependency provenance|Nix provenance differs"):
                    deps.unpack_verified(archive, entry, destination)
                self.assertFalse(destination.exists())

    def test_native_windows_provenance_is_bound_to_toolchain_and_sources(self):
        entry = {"name": "windows-gnu-runtime", "target": "x64mingw"}
        recipe_path = "dependencies/windows-gnu-runtime.json"
        recipe_hash = hashlib.sha256(b"recipe").hexdigest()
        build = {"builder_kind": "native-windows-zig", "toolchain_sha256": "c" * 64,
                 "recipe_sha256": recipe_hash, "reproduction_sha256": {recipe_path: recipe_hash}}
        for index, change in enumerate(({}, {"toolchain_sha256": "d" * 64},
                                        {"builder_derivation": "/nix/store/fake"},
                                        {"recipe_sha256": "e" * 64},
                                        {"reproduction_sha256": {recipe_path: "f" * 64}})):
            archive = write_archive(self.root / f"native-{index}.tar", {
                "schema_version": 3, **entry, "build": dict(build, **change),
                "source": {"native_toolchain": {"sha256": "c" * 64}},
            }, {f"sources/windows-gnu-runtime/{recipe_path}": b"recipe",
                "targets/x64mingw/crt2.obj": b"object"})
            destination = self.root / f"native-{index}"
            if index == 0:
                deps.unpack_verified(archive, entry, destination)
            else:
                with self.assertRaises(ValueError):
                    deps.unpack_verified(archive, entry, destination)
                self.assertFalse(destination.exists())

    def test_an_older_manifest_schema_is_rejected(self):
        archive = write_archive(self.root / "obsolete.tar", {"schema_version": 2, "name": "xkbcommon", "target": "x64glibc"}, {})
        with self.assertRaises(ValueError):
            deps.unpack_verified(archive, {"name": "xkbcommon", "target": "x64glibc"}, self.root / "obsolete")

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.entry = {
            "name": "macos-interfaces", "target": "macos-sysroot", "repository": "owner/repo",
            "release": "deps-macos-interfaces-1", "asset": "macos-interfaces-macos-sysroot.tar",
            "sha256": "0" * 64, "size": 1, "source_sha": "a" * 40,
            "source_ref": "refs/heads/main",
            "signer_workflow": "owner/repo/.github/workflows/dependencies.yml",
        }

    def archive(self, extra=(), manifest_change=None):
        files = {"targets/macos-sysroot/libc.a": b"libc", "targets/macos-sysroot/crt1.o": b"crt"}
        manifest = {"schema_version": 1, "name": "macos-interfaces", "target": "macos-sysroot",
                    "files": {name: {"size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
                              for name, data in files.items()}}
        if manifest_change:
            manifest_change(manifest)
        files["dependency.json"] = json.dumps(manifest).encode()
        archive = self.root / "artifact.tar"
        with tarfile.open(archive, "w") as packed:
            for name, data in files.items():
                member = tarfile.TarInfo(name)
                member.size = len(data)
                packed.addfile(member, io.BytesIO(data))
            for member in extra:
                packed.addfile(member)
        self.entry.update(sha256=deps.sha256(archive), size=archive.stat().st_size)
        return archive

    def test_tampering_is_rejected_before_signature_verification(self):
        archive = self.archive()
        data = bytearray(archive.read_bytes())
        data[600] ^= 1
        archive.write_bytes(data)
        with self.assertRaisesRegex(ValueError, "locked digest"):
            deps.verify_archive(archive, self.entry)

    def test_cached_artifacts_still_require_the_locked_digest(self):
        archive = self.archive()
        cache = self.root / "cache"
        cache.mkdir()
        cached = cache / (self.entry["sha256"] + ".tar")
        archive.rename(cached)
        data = bytearray(cached.read_bytes())
        data[600] ^= 1
        cached.write_bytes(data)
        with self.assertRaisesRegex(ValueError, "locked digest"):
            deps.fetch(self.entry, cache)

    def test_unsafe_duplicate_and_undeclared_members_are_rejected(self):
        for name, kind in [("../escape", tarfile.REGTYPE),
                           ("/escape", tarfile.REGTYPE),
                           ("targets/macos-sysroot/libc.a", tarfile.REGTYPE),
                           ("targets/macos-sysroot/undeclared", tarfile.REGTYPE),
                           ("targets/macos-sysroot/link", tarfile.SYMTYPE),
                           ("targets/macos-sysroot/hardlink", tarfile.LNKTYPE),
                           ("targets/macos-sysroot/fifo", tarfile.FIFOTYPE)]:
            with self.subTest(name=name):
                member = tarfile.TarInfo(name)
                member.type = kind
                member.linkname = "../../escape"
                archive = self.archive(extra=[member])
                with self.assertRaises(ValueError):
                    deps.unpack_verified(archive, self.entry, self.root / "output")
                self.assertFalse((self.root / "output").exists())

    def test_manifest_identity_inventory_and_member_digests_are_checked(self):
        for change in [lambda m: m.update(target="arm64mac"),
                       lambda m: m.update(name="other"),
                       lambda m: m["files"].pop("targets/macos-sysroot/libc.a"),
                       lambda m: m["files"]["targets/macos-sysroot/libc.a"].update(sha256="0" * 64)]:
            archive = self.archive(manifest_change=change)
            with self.assertRaises(ValueError):
                deps.unpack_verified(archive, self.entry, self.root / "output")
            self.assertFalse((self.root / "output").exists())

    def test_failed_extraction_never_publishes_a_partial_tree(self):
        archive = self.archive()
        with patch.object(deps.shutil, "copyfileobj", side_effect=OSError("disk full")):
            with self.assertRaisesRegex(OSError, "disk full"):
                deps.unpack_verified(archive, self.entry, self.root / "output")
        self.assertFalse((self.root / "output").exists())
        deps.unpack_verified(archive, self.entry, self.root / "output")
        self.assertTrue((self.root / "output/targets/macos-sysroot/crt1.o").is_file())

    def test_download_limits_and_digest_failures_leave_no_cached_artifact(self):
        archive = self.archive()
        original = archive.read_bytes()
        corrupt = bytearray(original)
        corrupt[600] ^= 1
        for data in (original[:-1], original + b"x", bytes(corrupt)):
            cache = self.root / "cache"
            with patch.object(deps, "urlopen", return_value=io.BytesIO(data)):
                with self.assertRaises(ValueError):
                    deps.fetch(self.entry, cache)
            self.assertEqual(list(cache.iterdir()), [])

    def test_download_closes_temporary_file_before_verification_and_cleanup(self):
        data = self.archive().read_bytes()
        original_temporary = deps.tempfile.NamedTemporaryFile
        opened = []

        def temporary(*args, **kwargs):
            handle = original_temporary(*args, **kwargs)
            opened.append(handle)
            return handle

        def verify(*args):
            self.assertTrue(all(handle.closed for handle in opened))
            raise ValueError("rejected")

        cache = self.root / "closed-cache"
        with patch.object(deps.tempfile, "NamedTemporaryFile", side_effect=temporary), patch.object(
                deps, "urlopen", return_value=io.BytesIO(data)), patch.object(
                deps, "verify_archive", side_effect=verify):
            with self.assertRaisesRegex(ValueError, "rejected"):
                deps.fetch(self.entry, cache)
        self.assertEqual(list(cache.iterdir()), [])



if __name__ == "__main__":
    unittest.main()

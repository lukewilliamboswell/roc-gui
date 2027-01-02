from pathlib import Path
import tempfile
import unittest
import zipfile

import host_notice_payload
from cargo_build_evidence import reject_private_paths, sanitized_json, sanitized_messages
from host_build_identity import HOST_FILES, validate_outputs
import web_archive


class HostReleasePolicyTests(unittest.TestCase):
    def test_packaged_output_must_equal_captured_cargo_output(self):
        data = b"host"
        cargo = {"name": "libhost.a", "sha256": host_notice_payload.digest(data), "size": len(data)}
        receipt = {
            "schema_version": 1,
            "target": "x64glibc",
            "source_fingerprint": "f" * 64,
            "outputs": {"libhost.a": {"sha256": cargo["sha256"], "size": cargo["size"]}},
        }
        validate_outputs(receipt, "x64glibc", "f" * 64, cargo, {"libhost.a": data})
        with self.assertRaisesRegex(ValueError, "captured build receipt"):
            validate_outputs(receipt, "x64glibc", "f" * 64, cargo, {"libhost.a": b"replacement"})

    def test_windows_host_releases_its_derived_import_library_and_not_its_resource(self):
        self.assertEqual(HOST_FILES["x64mingw"], ("libhost.a", "windows-imports.lib"))

    def test_windows_debug_strip_receipt_binds_raw_separated_and_final_archives(self):
        def identity(data):
            return {"sha256": host_notice_payload.digest(data), "size": len(data)}

        raw = identity(b"cargo")
        intermediate = identity(b"separated")
        host = b"stripped"
        imports = b"imports"
        receipt = {
            "schema_version": 3,
            "target": "x64mingw",
            "tools": {name: {"sha256": "a" * 64, "version": "test"}
                      for name in ("zig", "windows_gnu_coff.py", "strip")},
            "archives": {"libhost.a": {
                "operation": "separate-coff-imports-and-strip-debug-v1",
                "input": raw,
                "output": identity(host),
                "separation": {
                    "operation": "separate-coff-imports-v1",
                    "input": raw,
                    "output": intermediate,
                },
                "steps": [
                    {"tool": "windows_gnu_coff.py", "args": ["separate($INPUT, $OUTPUT, $INVENTORY, $ZIG)"]},
                    {"tool": "zig", "args": ["ar", "s", "$OUTPUT"]},
                    {"tool": "strip", "args": ["--strip-debug", "libhost.a"]},
                ],
            }},
            "imports": {
                "schema_version": 1,
                "operation": "derive-windows-imports-v1",
                "host": raw,
                "output": identity(imports),
                "imports": [["KERNEL32.dll", "ExitProcess", 0]],
            },
        }
        original = dict(raw, name="libhost.a")
        outputs = {"libhost.a": host, "windows-imports.lib": imports}
        host_notice_payload.validate_normalization(receipt, "x64mingw", original, host, outputs)
        receipt["archives"]["libhost.a"]["separation"]["input"] = intermediate
        with self.assertRaisesRegex(ValueError, "no separated archive identity"):
            host_notice_payload.validate_normalization(receipt, "x64mingw", original, host, outputs)

    def test_a_page_is_bound_to_the_module_that_it_was_made_from(self):
        def identity(data):
            return {"sha256": host_notice_payload.digest(data), "size": len(data)}

        outputs = {name: name.encode() for name in HOST_FILES["wasm32"]}
        linked = outputs["libwebapp.a"]
        cargo = dict(identity(linked), name="libwebapp.a", module=identity(b"module"))
        receipt = {"schema_version": 1, "target": "wasm32", "operation": "bind-and-optimize-page-v1",
                   "tools": {name: {"sha256": "a" * 64, "version": "test"} for name in ("wasm-bindgen", "wasm-opt")},
                   "archive": identity(linked), "module": identity(b"module"),
                   "page": {name: identity(data) for name, data in outputs.items() if name != "libwebapp.a"}}
        host_notice_payload.validate_normalization(receipt, "wasm32", cargo, linked, outputs)
        with self.assertRaisesRegex(ValueError, "packaged page differs"):
            host_notice_payload.validate_normalization(receipt, "wasm32", cargo, linked, dict(outputs, **{"page/host.js": b"other"}))
        with self.assertRaisesRegex(ValueError, "page receipt differs"):
            host_notice_payload.validate_normalization(receipt, "wasm32", dict(cargo, module=identity(b"other")), linked, outputs)

    def test_equal_pages_make_equal_archives(self):
        with tempfile.TemporaryDirectory() as temporary:
            first, second = Path(temporary) / "first.zip", Path(temporary) / "second.zip"
            web_archive.write({"index.html": b"page", "fonts/a.ttf": b"font"}, first)
            web_archive.write({"fonts/a.ttf": b"font", "index.html": b"page"}, second)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            with zipfile.ZipFile(first) as archive:
                self.assertEqual(archive.read("index.html"), b"page")

    def test_notice_archive_rejects_missing_or_changed_index(self):
        packed = host_notice_payload.pack_notices({"LICENSE": b"terms"})
        self.assertIn("LICENSE", host_notice_payload.validate_notice_archive(packed))
        changed = bytearray(packed)
        changed[len(changed) // 2] ^= 0xFF
        with self.assertRaises(Exception):
            host_notice_payload.validate_notice_archive(bytes(changed))

    def test_retained_cargo_evidence_removes_private_paths(self):
        replacements = [("/Users/person/project", "$WORKSPACE"), ("/Users/person", "$USER_HOME")]
        metadata = sanitized_json(b'{"manifest_path":"/Users/person/project/Cargo.toml"}', replacements)
        messages = sanitized_messages(
            b'{"path":"/Users/person/.cargo/source"}\nwarning at /Users/person/project/src/lib.rs\n',
            replacements,
        )
        self.assertNotIn(b"/Users/person", metadata + messages)
        self.assertIn(b"$WORKSPACE/Cargo.toml", metadata)
        self.assertIn(b"$USER_HOME/.cargo/source", messages)

    def test_release_host_rejects_embedded_private_paths(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "checkout"
            root.mkdir()
            reject_private_paths(b"ordinary archive", root, Path(temporary) / "home")
            # A refusal names the identity it found, so a build log says which.
            with self.assertRaisesRegex(ValueError, "private path: .*the checkout"):
                reject_private_paths((str(root) + "/src/lib.rs").encode(), root, Path(temporary) / "home")
            with self.assertRaisesRegex(ValueError, "private path: a user home"):
                reject_private_paths(b"/Users/runner/upstream/toolchain.rs", root, Path(temporary) / "home")


if __name__ == "__main__":
    unittest.main()

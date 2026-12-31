#!/usr/bin/env python3
"""Build the native host once and capture evidence for the exact output."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile

from cargo_build_evidence import capture
from host_build_identity import CARGO_MODULES, PAGE_FILES, TARGETS, record_outputs, source_fingerprint
from normalize_host_archive import identity, normalize

ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--web", action="store_true", help="Build what a web page is made of, on Linux, in place of the native host")
    args = parser.parse_args()
    target = TARGETS.get((platform.system(), platform.machine()))
    if args.web:
        target = "wasm32" if target == "x64glibc" else None
    if target is None:
        raise ValueError("host evidence requires a supported native runner")
    fingerprint = source_fingerprint(ROOT)
    host = capture(ROOT, target, args.evidence.resolve(), args.jobs, os.environ.copy(), fingerprint)
    destination = args.output.resolve()
    destination.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(host, destination / host.name)
    if target in CARGO_MODULES:
        shutil.copyfile(host.with_name(CARGO_MODULES[target]), destination / CARGO_MODULES[target])
    # Sealed against the archive Cargo produced, before anything transforms it.
    record_outputs(ROOT, target, destination, args.evidence.resolve(), fingerprint)
    if target == "x64mingw":
        receipt = separate_windows_imports(destination / "libhost.a", host)
    elif target == "wasm32":
        receipt = make_page(destination, host.name)
    else:
        receipt = normalize(destination / "libhost.a", target, ROOT)
    (destination / "normalization.json").write_text(json.dumps(receipt, indent=2) + "\n")


def make_page(destination, archive):
    """Make a page's files from the module that Cargo built, and say how."""
    from cargo_build_evidence import reject_private_paths

    tools = {}
    for name in ("wasm-bindgen", "wasm-opt"):
        tool = Path(shutil.which(os.environ.get(name.upper().replace("-", "_"), name)) or name).resolve()
        version = subprocess.check_output([str(tool), "--version"], text=True).strip()
        tools[name] = {"sha256": identity(tool.read_bytes())["sha256"], "version": version}
    # Its glue belongs to the crate of the same version, whose notices a page has.
    [locked] = re.findall(r'name = "wasm-bindgen"\nversion = "([^"]+)"', (ROOT / "Cargo.lock").read_text())
    if tools["wasm-bindgen"]["version"] != "wasm-bindgen " + locked:
        raise ValueError("wasm-bindgen is another version than the one in Cargo.lock")
    module, page = destination / CARGO_MODULES["wasm32"], destination / "page"
    subprocess.run(["node", str(ROOT / "web/build.mjs"), "--page", str(module), str(page)], check=True, timeout=1800)
    made = {path.relative_to(page).as_posix(): path.read_bytes() for path in page.rglob("*") if path.is_file()}
    if set(made) != set(PAGE_FILES):
        raise ValueError("a page has other files than its inventory: " + ", ".join(sorted(set(made) ^ set(PAGE_FILES))))
    linked = (destination / archive).read_bytes()
    for data in (linked, *made.values()):
        reject_private_paths(data, ROOT)
    return {"schema_version": 1, "target": "wasm32", "operation": "bind-and-optimize-page-v1", "tools": tools,
            "archive": identity(linked), "module": identity(module.read_bytes()),
            "page": {f"page/{name}": identity(data) for name, data in sorted(made.items())}}


def separate_windows_imports(host, built):
    """Separate the archive's own import members and derive the import library.

    `built` is the archive the Windows build left in its payload; the build's
    unsanitized Cargo messages lie beside that payload until this process
    exits, and name the native libraries and search paths the derivation reads.
    """
    from cargo_build_evidence import reject_private_paths
    from link_input_artifacts import install as install_link_inputs
    from windows_gnu_build import zig_toolchain
    from windows_link_imports import OUTPUT, prepare

    with tempfile.TemporaryDirectory(prefix="roc-gui-windows-normalize-") as temporary:
        zig = zig_toolchain(Path(temporary) / "tools")
        staged = Path(temporary) / "staged"
        staged.mkdir()
        # The runtime the import library is derived against is the one the
        # final link uses: the locked, released linker inputs.
        runtime = Path(temporary) / "runtime"
        install_link_inputs("x64mingw", runtime)
        receipt = prepare(host, built.parent.parent / "cargo.jsonl", runtime, zig, staged)
        for name in (host.name, OUTPUT):
            data = (staged / name).read_bytes()
            reject_private_paths(data, ROOT)
            (host.parent / name).write_bytes(data)
    return receipt


if __name__ == "__main__":
    main()

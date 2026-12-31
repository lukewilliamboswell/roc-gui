#!/usr/bin/env python3
"""Stage the native host and its linker inputs for scripts/build.roc.

The Windows host also has its own toolchain, so this builds it.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import tempfile

from link_input_artifacts import install

ROOT = Path(__file__).resolve().parents[1]
CARGO_TARGET = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")


def macos_sysroot(destination: Path, profile: str) -> dict:
    """Generate the interfaces, for the producer that has yet to release them."""
    from build_macos_stubs import generate
    generated = destination.parent / "macos-sysroot"
    manifest = generate(CARGO_TARGET / profile, generated)
    destination.mkdir(parents=True)
    shutil.copytree(generated, destination / "macos-sysroot")
    return {"schema_version": 1, "bootstrap": manifest}


def replace(staged: Path, destination: Path) -> None:
    if destination.exists():
        shutil.rmtree(destination)
    staged.rename(destination)


def build_windows(debug: bool, staged: Path) -> None:
    """Build the GNU host with pinned tools, stage the verified runtime, and
    derive the one import library the host's link references."""
    from windows_gnu_build import TRIPLE, execute
    from windows_link_imports import prepare

    dependencies = install("x64mingw", staged)
    with tempfile.TemporaryDirectory(prefix="roc-gui-windows-build-") as temporary:
        build = Path(temporary) / "build"
        payload, zig, _environment = execute(build, jobs=os.cpu_count() or 2,
                                             cargo_target=CARGO_TARGET, debug=debug)
        receipt = prepare(payload / "libhost.a", build / "cargo.jsonl", staged, zig, staged,
                          is_local=True)
    (staged / "normalization.json").write_text(json.dumps(receipt, indent=2) + "\n")
    (staged / "link-inputs.json").write_text(json.dumps({
        "schema_version": 1, "dependencies": dependencies, "rust_target": TRIPLE,
        "manifest": "crates/host/windows/roc-gui.manifest.xml",
    }, indent=2) + "\n")


def stage(target: str, staged: Path, profile: str, *, generated: bool, skip: bool) -> None:
    if skip:
        previous = ROOT / "platform/targets" / target
        shutil.copytree(previous, staged) if previous.exists() else staged.mkdir()
    else:
        receipt = macos_sysroot(staged, profile) if generated else install(target, staged)
        (staged / "link-inputs.json").write_text(json.dumps(receipt, indent=2) + "\n")
    shutil.copy2(CARGO_TARGET / profile / "libhost.a", staged / "libhost.a")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True)
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--generate-inputs", action="store_true")
    parser.add_argument("--skip-inputs", action="store_true")
    args = parser.parse_args()
    if args.generate_inputs and args.target != "arm64mac":
        parser.error("only the macOS interfaces are generated from a host")
    targets = ROOT / "platform/targets"
    targets.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=targets, prefix=".stage-") as temporary:
        staged = Path(temporary) / args.target
        if args.target == "x64mingw":
            build_windows(args.debug, staged)
        else:
            stage(args.target, staged, "debug" if args.debug else "release",
                  generated=args.generate_inputs, skip=args.skip_inputs)
        replace(staged, targets / args.target)

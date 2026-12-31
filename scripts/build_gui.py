#!/usr/bin/env python3
"""Build the `gui` tool of a release for each system that the release supports:

    python3 scripts/build_gui.py VERSION OUTPUT

basic-cli's bundle has a finished host for every target, so Roc links all three
here and none needs its own system. The Linux tool is static, so it runs on any
distribution. Each goes into an archive with the licences of what it contains.
"""
import argparse
import gzip
import io
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
# The platform's target, and basic-cli's for the same system.
TARGETS = {"x64glibc": "x64musl", "arm64mac": "arm64mac", "x64mingw": "x64win"}


def archive_name(version, target):
    return f"gui-{version}-{target}.tar.gz"


def sources(version, into):
    """The committed sources, with the release's version written into them."""
    packed = subprocess.run(["git", "archive", "HEAD", "cli", "observatory"], cwd=ROOT, check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(packed)) as files:
        files.extractall(into, filter="data")
    path = into / "cli/Version.roc"
    text = path.read_text()
    if text.count('release = ""') != 1:
        raise SystemExit("cli/Version.roc has no place for the version")
    path.write_text(text.replace('release = ""', f'release = "{version}"'))


def notices():
    """The licences of basic-cli and of what its hosts contain, from its bundle."""
    header = (ROOT / "cli/main.roc").read_text()
    digest = re.search(r'basic-cli/releases/download/[^/"]+/(\w+)\.tar\.zst"', header).group(1)
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    bundle = cache / "roc/packages" / digest
    windows = bundle / "targets/x64win/licenses"
    return {
        "LICENSE": ROOT / "LICENSE",
        "licenses/basic-cli-LICENSE": bundle / "LICENSE",
        "licenses/THIRD_PARTY_LICENSES.md": bundle / "THIRD_PARTY_LICENSES.md",
        "licenses/roc-UPL-1.0.txt": windows / "roc-UPL-1.0.txt",
        # basic-cli keeps Rust's own notices here for all of its targets.
        "licenses/COPYRIGHT-library.html": windows / "rust/COPYRIGHT-library.html",
    }


def pack(output, files):
    """Equal files make an equal archive."""
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as packed, \
            tarfile.open(fileobj=packed, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, path in sorted(files.items()):
            entry = tarfile.TarInfo(name)
            entry.size = path.stat().st_size
            entry.mode = 0o755 if name in ("gui", "gui.exe") else 0o644
            with path.open("rb") as content:
                archive.addfile(entry, content)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as made:
        stage = Path(made)
        sources(args.version, stage)
        for target, built_for in TARGETS.items():
            name = "gui.exe" if target == "x64mingw" else "gui"
            program = stage / target / name
            program.parent.mkdir()
            subprocess.run(["roc", "build", "cli/main.roc", "--opt=speed", f"--target={built_for}", f"--output={program}"], cwd=stage, check=True)
            pack(args.output / archive_name(args.version, target), {name: program, **notices()})


if __name__ == "__main__":
    main()

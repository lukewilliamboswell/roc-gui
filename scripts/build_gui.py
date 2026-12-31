#!/usr/bin/env python3
"""Bundle the `gui` tool of a release:

    python3 scripts/build_gui.py VERSION OUTPUT

`roc install gui URL` checks the bundle's hash and builds the tool on the
machine that will run it, so one file serves every system and none is a
program that somebody downloads.
"""
import argparse
import io
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def prefix(version):
    """What stands before the hash. Roc reads no version with dots in a file's name."""
    return f"gui-{version.replace('.', '_')}-"


def replace_one(path, old, new):
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        raise SystemExit(f"{path.name} has no single place for {new!r}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


def stage(version, into):
    """The committed sources as one tree, with the release's version in them."""
    packed = subprocess.run(["git", "archive", "HEAD", "cli", "observatory", "LICENSE"],
                            cwd=ROOT, check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(packed)) as files:
        files.extractall(into, filter="data")
    tool = into / "cli"
    # The viewer is an application of its own, and the tool does not need it.
    shutil.rmtree(into / "observatory/viewer")
    (into / "observatory").rename(tool / "observatory")
    (into / "LICENSE").rename(tool / "LICENSE")
    replace_one(tool / "main.roc", '"../observatory/main.roc"', '"observatory/main.roc"')
    replace_one(tool / "Version.roc", 'release = ""', f'release = "{version}"')
    return tool


def bundle(version, output):
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as made:
        made = Path(made)
        tool = stage(version, made)
        files = sorted(path.relative_to(tool).as_posix() for path in tool.rglob("*") if path.is_file())
        files.remove("main.roc")
        (made / "bundled").mkdir()
        subprocess.run(["roc", "test", "main.roc"], cwd=tool, check=True)
        subprocess.run(["roc", "bundle", "main.roc", *files, "--output-dir", made / "bundled"], cwd=tool, check=True)
        [built] = (made / "bundled").glob("*.tar.zst")
        return Path(shutil.copyfile(built, output / (prefix(version) + built.name)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    print(bundle(args.version, args.output))

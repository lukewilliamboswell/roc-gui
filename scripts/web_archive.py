#!/usr/bin/env python3
"""Write roc-gui-web-VERSION.zip: the files of a web page, for `gui build --web`.

    python3 scripts/web_archive.py VERSION HOSTS OUTPUT

HOSTS holds the sealed archives of every target, and the files come unchanged
from the one for wasm32. Equal files make an equal archive.
"""

import argparse
from pathlib import Path
import tempfile
import zipfile

from dependency_artifacts import unpack_verified
from gui_host_artifacts import ROOT, page_files, validate_host
from host_build_identity import source_fingerprint


def write(files, output):
    # No entry has a date, or anything else of the machine that writes it.
    with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name, data in sorted(files.items()):
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version")
    parser.add_argument("hosts", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="roc-gui-web-") as temporary:
        tree = Path(temporary) / "host"
        unpack_verified(args.hosts / "gui-host-wasm32.tar", {"name": "gui-host", "target": "wasm32"}, tree)
        validate_host(tree, "wasm32", source_fingerprint(ROOT), ROOT)
        write(page_files(tree), args.output / f"roc-gui-web-{args.version}.zip")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Final-link the exact producer candidates and open a window outside Nix."""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from link_input_artifacts import COMPONENTS, unpack_component

ROOT = Path(__file__).resolve().parents[1]


def validate(components, roc):
    if os.environ.get("IN_NIX_SHELL") or os.environ.get("LD_LIBRARY_PATH"):
        raise ValueError("portability validation must run outside the Nix shell and library overrides")
    target = ROOT / "platform/targets/x64glibc"
    if not (target / "libhost.a").is_file():
        raise ValueError("build the production host with --skip-inputs first")
    with tempfile.TemporaryDirectory(prefix="roc-gui-linux-candidate-") as temporary:
        stage = Path(temporary)
        runtime = stage / "runtime"
        runtime.mkdir()
        for name, triple in COMPONENTS["x64glibc"]:
            unpack_component(components / f"{name}-{triple}.tar", name, triple, stage / name)
            for file in (stage / name / "targets" / triple).iterdir():
                shutil.copyfile(file, target / file.name)
                if file.suffix != ".so":
                    continue
                dynamic = subprocess.check_output(["readelf", "--dynamic", str(file)], text=True)
                if "(RPATH)" in dynamic or "(RUNPATH)" in dynamic or any(
                        "/" in needed for needed in re.findall(r"\(NEEDED\).*\[([^]]+)\]", dynamic)):
                    raise ValueError("nonportable ELF dependency: " + file.name)
                if name == "xkbcommon":
                    sonames = re.findall(r"\(SONAME\).*\[([^]]+)\]", dynamic)
                    if len(sonames) != 1 or "/" in sonames[0]:
                        raise ValueError("invalid candidate SONAME")
                    shutil.copyfile(file, runtime / sonames[0])
        # Load the exact candidate library. The glibc files are link
        # interfaces and resolve to the system's own.
        subprocess.run([roc, "cli/main.roc", "test", "examples/counter-tea", "--window"],
                       cwd=ROOT, env=dict(os.environ, LD_LIBRARY_PATH=str(runtime)), check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("components", type=Path)
    parser.add_argument("--roc", default="roc")
    args = parser.parse_args()
    validate(args.components.resolve(), args.roc)

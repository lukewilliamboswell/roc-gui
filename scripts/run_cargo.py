#!/usr/bin/env python3
"""Run Cargo with the SDK that belongs to the selected Xcode.

GPUI compiles Metal shaders with Xcode, and a Nix shell names its own SDK, so
xcrun would not find the matching Metal toolchain.
"""

import os
import platform
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]

environment = os.environ.copy()
if platform.system() == "Darwin" and environment.get("IN_NIX_SHELL"):
    environment.pop("DEVELOPER_DIR", None)
    environment["DEVELOPER_DIR"] = subprocess.check_output(
        ["/usr/bin/xcode-select", "-p"], text=True, env=environment,
    ).strip()
    environment["PATH"] = "/usr/bin" + os.pathsep + environment["PATH"]
    environment["SDKROOT"] = subprocess.check_output(
        ["/usr/bin/xcrun", "--sdk", "macosx", "--show-sdk-path"],
        text=True, env=environment,
    ).strip()
sys.exit(subprocess.run(["cargo", *sys.argv[1:]], cwd=ROOT, env=environment).returncode)

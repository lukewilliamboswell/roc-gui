#!/usr/bin/env python3
"""Install what a published application needs from a Linux runner to start.

The shared release-compatibility workflow and the release's own bundle tests
run this on every system; only Linux needs anything.
"""
import platform
import subprocess

if platform.system() == "Linux":
    subprocess.run(["sudo", "apt-get", "update"], check=True)
    subprocess.run(["sudo", "apt-get", "install", "-y", "libfontconfig1", "libxkbcommon0",
                    "libvulkan1", "mesa-vulkan-drivers"], check=True)

#!/usr/bin/env python3
"""Fetch locked archives and verify reviewed content before extraction.

A cache is transport storage, never a trust authority: every use checks the
locked size and digest. Published attestations provide optional provenance
evidence, but consuming a reviewed lock does not depend on an online service.
"""

import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import tarfile
import tempfile
from urllib.request import urlopen

MAX_ARCHIVE_BYTES = 2 * 1024 ** 3
MAX_FILES = 4096
HEX256 = re.compile(r"[0-9a-f]{64}")
NATIVE_LINUX = ("glibc", "unwind", "xkbcommon")


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def verify_archive(path, entry):
    if path.is_symlink() or path.stat().st_size != entry["size"] or sha256(path) != entry["sha256"]:
        raise ValueError("dependency archive differs from its locked digest or size")


def fetch(entry, cache):
    cache.mkdir(parents=True, exist_ok=True)
    archive = cache / (entry["sha256"] + ".tar")
    if not archive.exists():
        url = (f"https://github.com/{entry['repository']}/releases/download/"
               f"{entry['release']}/{entry['asset']}")
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as pending:
            path = Path(pending.name)
        try:
            with path.open("wb") as output, urlopen(url, timeout=60) as response:
                remaining = entry["size"]
                while remaining:
                    chunk = response.read(min(1024 ** 2, remaining))
                    if not chunk:
                        raise ValueError("truncated dependency download")
                    output.write(chunk)
                    remaining -= len(chunk)
                if response.read(1):
                    raise ValueError("dependency download exceeds locked size")
            # Close the writer before another process reads the file and before
            # publication or cleanup: Windows does not allow unlinking it open.
            verify_archive(path, entry)
            try:
                os.link(path, archive)
            except FileExistsError:
                pass
        finally:
            path.unlink(missing_ok=True)
    verify_archive(archive, entry)
    return archive


def unpack_verified(archive, entry, destination):
    """Validate a verified archive completely before creating its destination.

    Callers must verify_archive first. Only regular files with canonical paths
    are accepted; tar links, special files, duplicates, and undeclared files fail.
    """
    if destination.exists():
        raise ValueError("dependency extraction destination already exists")
    with tarfile.open(archive, "r:") as packed:
        members = {}
        total = 0
        for member in packed:
            name = member.name
            path = PurePosixPath(name)
            if (not member.isfile() or path.is_absolute() or ".." in path.parts
                    or str(path) != name or "\\" in name or name in members):
                raise ValueError("unsafe or duplicate dependency archive member")
            if member.size < 0:
                raise ValueError("negative dependency member size")
            members[name] = member
            total += member.size
            if len(members) > MAX_FILES or total > MAX_ARCHIVE_BYTES:
                raise ValueError("dependency archive exceeds extraction limits")
        metadata = members.get("dependency.json")
        if metadata is None or metadata.size > 1024 ** 2:
            raise ValueError("missing or oversized dependency manifest")
        manifest = json.load(packed.extractfile(metadata))
        if (manifest.get("name") != entry["name"]
                or manifest.get("target") != entry["target"]):
            raise ValueError("dependency manifest identity mismatch")
        allowed = ({4} if entry["name"] in NATIVE_LINUX else
                   {3, 4} if entry["name"] == "windows-gnu-runtime" else {1})
        if manifest["schema_version"] not in allowed:
            raise ValueError("dependency manifest is not the producer's current format")
        if manifest["schema_version"] == 4:
            pin_field = "nixpkgs_pin_sha256"
            build = manifest.get("build", {})
            if ((entry["name"], entry["target"]) not in {
                    (name, "x64glibc") for name in NATIVE_LINUX}
                    | {("windows-gnu-runtime", "x64mingw")}
                    or not re.fullmatch(r"/nix/store/[a-z0-9]{32}-[^/]+\.drv", build.get("builder_derivation", ""))
                    or not re.fullmatch(r"[0-9a-f]{40}", build.get("nixpkgs_revision", ""))
                    or not re.fullmatch(r"sha256-[A-Za-z0-9+/]{43}=", build.get("nixpkgs_nar_hash", ""))
                    or any(not HEX256.fullmatch(build.get(key, "")) for key in
                           (pin_field, "nix_recipe_sha256"))
                    or "builder_image" in build or "builder_recipe_sha256" in build):
                raise ValueError("invalid Nix dependency provenance")
        if manifest["schema_version"] == 3:
            build = manifest.get("build", {})
            source = manifest.get("source", {})
            pin = source.get("native_toolchain", {})
            if ((entry["name"], entry["target"]) != ("windows-gnu-runtime", "x64mingw")
                    or build.get("builder_kind") != "native-windows-zig"
                    or not HEX256.fullmatch(build.get("toolchain_sha256", ""))
                    or build["toolchain_sha256"] != pin.get("sha256")
                    or "builder_image" in build or "builder_derivation" in build):
                raise ValueError("invalid native Windows dependency provenance")
        files = manifest.get("files")
        if not isinstance(files, dict) or set(files) != set(members) - {"dependency.json"}:
            raise ValueError("dependency file inventory differs from archive")
        for name, record in files.items():
            if not (name.startswith(f"targets/{entry['target']}/")
                    or name.startswith(f"licenses/{entry['name']}/")
                    or name.startswith(f"sources/{entry['name']}/")):
                raise ValueError("dependency file is outside its target, license, or source directory")
            if (set(record) != {"size", "sha256"} or record["size"] != members[name].size
                    or not HEX256.fullmatch(record["sha256"])):
                raise ValueError("invalid dependency file record")
            with packed.extractfile(members[name]) as source:
                if hashlib.file_digest(source, "sha256").hexdigest() != record["sha256"]:
                    raise ValueError("dependency file digest mismatch")
        if manifest["schema_version"] == 4:
            pinned = "dependencies/nixpkgs-pin.nix"
            for field, relative in ((pin_field, pinned),
                                    ("nix_recipe_sha256", "dependencies/windows-gnu-runtime/default.nix"
                                     if entry["name"] == "windows-gnu-runtime" else "dependencies/linux/default.nix")):
                source = files.get(f"sources/{entry['name']}/{relative}")
                if source is None or source["sha256"] != build[field]:
                    raise ValueError("Nix provenance differs from corresponding source")
        if manifest["schema_version"] in (3, 4) and entry["name"] == "windows-gnu-runtime":
            build = manifest["build"]
            reproduction = build.get("reproduction_sha256", {})
            if not reproduction or not HEX256.fullmatch(build.get("recipe_sha256", "")):
                raise ValueError("missing Windows runtime reproduction provenance")
            for relative, expected in reproduction.items():
                record = files.get(f"sources/windows-gnu-runtime/{relative}")
                if record is None or record["sha256"] != expected:
                    raise ValueError("Windows runtime provenance differs from corresponding source")
            recipe = files.get("sources/windows-gnu-runtime/dependencies/windows-gnu-runtime.json")
            if recipe is None or recipe["sha256"] != build["recipe_sha256"]:
                raise ValueError("Windows runtime recipe differs from corresponding source")
        destination.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".dependency-") as temporary:
            stage = Path(temporary) / "contents"
            stage.mkdir()
            for name, member in members.items():
                path = stage / name
                path.parent.mkdir(parents=True, exist_ok=True)
                with packed.extractfile(member) as source, path.open("xb") as output:
                    shutil.copyfileobj(source, output)
            stage.rename(destination)
    return manifest


def nix_source_inventory(name):
    """Exact corresponding-source inventory for the Linux Nix-built archives."""
    common = {"dependencies/nixpkgs-pin.nix", "dependencies/linux/default.nix", "scripts/nix_link_inputs.py",
              "scripts/dependency_archive.py", "scripts/dependency_artifacts.py",
              f"scripts/build_{name}.py", f"dependencies/{name}.json"}
    if name == "xkbcommon":
        common.update({"test/dependencies/xkbcommon.c", "source.tar.gz",
                       "dependencies/xkbcommon/zig.ini", "dependencies/xkbcommon/cc.sh"})
    elif name == "glibc":
        common.update({"source.tar.xz", "test/dependencies/glibc.c", "dependencies/glibc/COPYING.LIB"})
        common.update("dependencies/glibc/LICENSE-LINUX-" + suffix for suffix in
                      ("GPL-2.0", "GPL-1.0", "LGPL-2.0", "LGPL-2.1", "Linux-syscall-note", "MIT", "BSD-3-Clause"))
    elif name == "unwind":
        common.update({"source.tar.xz", "scripts/build_glibc.py", "scripts/test_unwind_rust.py",
                       "test/dependencies/unwind.cpp", "test/dependencies/unwind.rs", "test/dependencies/unwind-rust.c"})
    else:
        raise ValueError("unknown Nix component")
    return {f"sources/{name}/{path}" for path in common}

"""Bind host notice selection to a successful native Cargo build and its lock."""

import atexit
import hashlib
import json
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

from host_build_identity import CARGO_MODULES, RUST, source_fingerprint

EVIDENCE_SCHEMA = 3

TARGETS = {"x64glibc": "x86_64-unknown-linux-gnu", "arm64mac": "aarch64-apple-darwin",
           "x64mingw": "x86_64-pc-windows-gnullvm", "wasm32": "wasm32-unknown-unknown"}
# The Windows host cross-compiles: Rust runs as an MSVC-hosted compiler and
# emits the GNU target Zig links. Linux compiles the page's modules. Every
# other target builds for its own host.
COMPILER_HOSTS = {"x64mingw": "x86_64-pc-windows-msvc", "wasm32": "x86_64-unknown-linux-gnu"}
# The workspace packages that a target's Cargo build is for, each with the
# kind, the name and the optimization of its one output.
NATIVE_ARTIFACTS = {"roc-gui-host": ("staticlib", "libhost.a", "3")}
ARTIFACTS = {"wasm32": {"roc-gui-web-app": ("staticlib", "libwebapp.a", "s"),
                        "roc-gui-web": ("cdylib", CARGO_MODULES["wasm32"], "s")}}


def artifacts(target):
    return ARTIFACTS.get(target, NATIVE_ARTIFACTS)


def compiler_host(target):
    return COMPILER_HOSTS.get(target, TARGETS[target])


def metadata_graph(data, names=tuple(NATIVE_ARTIFACTS)):
    """Keep a filtered graph tied to unambiguous host workspace roots."""
    metadata = json.loads(data)
    packages = {p["id"]: p for p in metadata["packages"]}
    if len(packages) != len(metadata["packages"]):
        raise ValueError("duplicate Cargo metadata package")
    roots = {p["id"]: p["name"] for p in packages.values() if p["name"] in names and p["source"] is None}
    if sorted(roots.values()) != sorted(names) or not set(roots) <= set(metadata["workspace_members"]):
        raise ValueError("Cargo evidence needs the platform host workspace package")
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    if len(nodes) != len(metadata["resolve"]["nodes"]):
        raise ValueError("duplicate Cargo metadata graph node")
    reachable, pending = set(), list(roots)
    while pending:
        identity = pending.pop()
        if identity in reachable:
            continue
        if identity not in nodes or identity not in packages:
            raise ValueError("incomplete Cargo metadata graph")
        reachable.add(identity)
        pending.extend(d["pkg"] for d in nodes[identity]["deps"]
                       if any(k["kind"] != "dev" for k in d["dep_kinds"]))
    return packages, roots, reachable


def evidence_files(target):
    """Name original captured documents required to reproduce crate selection."""
    files = ("metadata.json", "cargo.jsonl", "Cargo.lock", "evidence.json", "selection.json", "build.json", "git-sources.json")
    return files


def same_checkout_lock(captured, checkout):
    """Allow Git's Windows CRLF checkout while preserving all other lock bytes.

    Evidence retains and hashes the original captured bytes; this comparison is
    only for the same committed lock read from a different operating system.
    """
    return captured.replace(b"\r\n", b"\n") == checkout.replace(b"\r\n", b"\n")


def derive(metadata_bytes, messages_bytes, lock_bytes, target, host_bytes, host_record=None, *, module_bytes=None, fingerprint, source_root=None, git_sources=None, git_policy=None):
    """Select all compiled packages, including build tools, from complete output.

    The filtered metadata graph bounds package membership; original Cargo.lock
    identities bind registry packages. This is a conservative compilation set,
    not a claim that every selected object remains in the final static library.
    """
    from git_cargo_sources import POLICY, validate_record
    git_sources = git_sources or {}
    wanted = artifacts(target)
    packages, roots, reachable = metadata_graph(metadata_bytes, tuple(wanted))
    freetype = {identity for identity in reachable if packages[identity]["name"] == "freetype-sys"}
    if target == "x64glibc" and any(packages[identity]["version"] != "0.20.1"
                                    or packages[identity].get("links") != "freetype" for identity in freetype):
        raise ValueError("review the FreeType override for this dependency")
    compiled = set()
    scripts = []
    finished = False
    host_artifacts = {}
    for line in messages_bytes.splitlines():
        if not line.startswith(b"{"):
            continue  # A procedural macro can write ordinary diagnostic text.
        message = json.loads(line)
        reason = message.get("reason")
        if finished:
            raise ValueError("Cargo messages follow build completion")
        if reason == "build-finished":
            if message.get("success") is not True:
                raise ValueError("Cargo evidence records an unsuccessful build")
            finished = True
        elif reason in ("compiler-artifact", "build-script-executed"):
            identity = message["package_id"]
            if identity not in reachable or identity not in packages:
                raise ValueError("compiled package is outside the host metadata graph")
            if target == "x64glibc" and identity in freetype and (
                    reason == "build-script-executed" or "custom-build" in message["target"]["kind"]):
                raise ValueError("FreeType was built despite the override that leaves it out")
            compiled.add(identity)
            if reason == "build-script-executed":
                scripts.append({k: message[k] for k in ("package_id", "linked_libs", "linked_paths")})
            elif identity in roots and wanted[roots[identity]][0] in message["target"]["kind"]:
                name, optimization = wanted[roots[identity]][1:]
                if message["profile"]["test"] or message["profile"]["opt_level"] != optimization:
                    raise ValueError("host evidence requires the optimized library build")
                if name in host_artifacts:
                    raise ValueError("Cargo built a host artifact more than once")
                if not any(path.replace("\\", "/").rsplit("/", 1)[-1] == name for path in message["filenames"]):
                    raise ValueError("Cargo host artifact has an unexpected filename")
                host_artifacts[name] = message
    if not finished or len(host_artifacts) != len(wanted) or len(compiled) < 2:
        raise ValueError("incomplete Cargo host build evidence")
    host_name = next(iter(wanted.values()))[1]
    if host_bytes is not None:
        original_host = {"name": host_name, "sha256": hashlib.sha256(host_bytes).hexdigest(), "size": len(host_bytes)}
        if target in CARGO_MODULES:
            original_host["module"] = {"sha256": hashlib.sha256(module_bytes).hexdigest(), "size": len(module_bytes)}
        if host_record is not None and host_record != original_host:
            raise ValueError("Cargo host bytes differ from their recorded digest")
    else:
        if (not host_record or host_record.get("name") != host_name
                or not re.fullmatch(r"[0-9a-f]{64}", host_record.get("sha256", ""))
                or type(host_record.get("size")) is not int or host_record["size"] <= 0):
            raise ValueError("invalid original Cargo host digest")
        if (host_record.get("module") is not None) != (target in CARGO_MODULES):
            raise ValueError("Cargo host record has no or an unexpected module")
        original_host = host_record
    locked = {(p["name"], p["version"], p.get("source")): p.get("checksum")
              for p in tomllib.loads(lock_bytes.decode())["package"]}
    members = set(json.loads(metadata_bytes)["workspace_members"])
    selected = []
    report = []
    for identity in sorted(compiled):
        package = packages[identity]
        key = (package["name"], package["version"], package["source"])
        if key not in locked:
            raise ValueError("compiled package has no Cargo.lock identity: " + package["name"])
        source = package["source"]
        if source is not None:
            if source.startswith("git+"):
                # Cargo identifies Git sources by the resolved commit in the
                # source URL, not by a registry .crate archive checksum.
                if not re.fullmatch(r"git\+.+#[0-9a-f]{40}", source) or locked[key] is not None:
                    raise ValueError("compiled Git package has no pinned Cargo.lock revision")
            elif not source.startswith("registry+") or not re.fullmatch(r"[0-9a-f]{64}", locked[key] or ""):
                raise ValueError("compiled registry package has no Cargo.lock checksum")
        if package["source"] is None and identity not in members:
            raise ValueError("compiled path package is not one of the host's crates")
        record = {"id": identity, "name": package["name"], "version": package["version"],
                  "source": package["source"], "crate_sha256": locked[key],
                  "declared_license": package["license"]}
        if source is not None and source.startswith("git+"):
            record["git_source"] = validate_record(package, git_sources.get(identity, {}), git_policy or POLICY)
        selected.append(record)
        report.append({"package": package})
    if set(git_sources) != {p["id"] for p in selected if "git_source" in p}:
        raise ValueError("Git source evidence differs from compiled packages")
    evidence = {"schema_version": EVIDENCE_SCHEMA, "target": target, "rust_target": TARGETS[target],
                "source_fingerprint": fingerprint,
                "cargo_lock_sha256": hashlib.sha256(lock_bytes).hexdigest(),
                "metadata_sha256": hashlib.sha256(metadata_bytes).hexdigest(),
                "messages_sha256": hashlib.sha256(messages_bytes).hexdigest(),
                "host": original_host,
                "packages": selected, "build_script_links": scripts}
    return evidence, {"crates": report}


def macos_toolchain(environment):
    """Identify the selected shader tools without copying Apple distribution files."""
    def query(*arguments):
        return subprocess.check_output(arguments, env=environment, text=True).strip()
    tools = {}
    for name in ("metal", "metallib"):
        path = Path(query("xcrun", "-sdk", "macosx", "--find", name))
        version = subprocess.run([str(path), "--version"], env=environment, capture_output=True, text=True, timeout=30)
        version_output = "\n".join(line for line in (version.stdout + version.stderr).splitlines()
                                   if not line.startswith("InstalledDir:")) + "\n"
        tools[name] = {"sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                       "version_status": version.returncode, "version_output": version_output}
    return {"xcode": query("xcodebuild", "-version"),
            "sdk_version": query("xcrun", "-sdk", "macosx", "--show-sdk-version"),
            "sdk_build": query("xcrun", "-sdk", "macosx", "--show-sdk-build-version"),
            "tools": tools}


def sanitized_json(data, replacements):
    """Remove checkout, cache, and user-home identities from retained Cargo JSON."""
    def clean(value):
        if isinstance(value, str):
            for source, replacement in replacements:
                value = value.replace(source, replacement)
            return value
        if isinstance(value, list):
            return [clean(item) for item in value]
        if isinstance(value, dict):
            return {key: clean(item) for key, item in value.items()}
        return value
    return json.dumps(clean(json.loads(data)), separators=(",", ":")).encode()


def sanitized_messages(data, replacements):
    """Preserve Cargo's JSONL semantics while removing private path prefixes."""
    lines = []
    for line in data.splitlines():
        if line.startswith(b"{"):
            lines.append(sanitized_json(line, replacements))
        else:
            for source, replacement in replacements:
                line = line.replace(source.encode(), replacement.encode())
            lines.append(line)
    return b"\n".join(lines) + b"\n"


def reject_private_paths(data, root, user_home=None):
    """Do not publish build outputs containing checkout or user-home identity."""
    home = user_home or Path.home()
    # Naming which identity was found turns a refusal into something a build
    # log can act on, without repeating the path itself.
    prefixes = {str(root.absolute()): "the checkout", str(root.resolve()): "the checkout",
                str(home.absolute()): "a user home", str(home.resolve()): "a user home",
                "/Users/": "a user home", "/home/": "a user home"}
    found = sorted({name for prefix, name in prefixes.items() if prefix.encode() in data})
    if found:
        raise ValueError("Cargo host embeds a private path: " + " and ".join(found))


def macos_shaders(metadata, messages, target_directory, toolchain, host_digest):
    """Bind fresh GPUI shader outputs to their Cargo package and resulting host."""
    packages = [p for p in metadata["packages"] if p["name"] == "gpui_renderer_metal"]
    if len(packages) != 1 or packages[0]["version"] != "0.3.0":
        raise ValueError("review Mac shader inputs for the selected GPUI version")
    package = packages[0]
    records = [json.loads(line) for line in messages.splitlines() if line.startswith(b"{")]
    outputs = [Path(m["out_dir"]).resolve() for m in records
               if m.get("reason") == "build-script-executed" and m["package_id"] == package["id"]]
    if len(outputs) != 1 or not outputs[0].is_relative_to(target_directory.resolve()):
        raise ValueError("missing fresh GPUI shader output directory")
    def record(path):
        data = path.read_bytes()
        if not data:
            raise ValueError("empty GPUI shader input or output")
        return {"sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
    return {"schema_version": 2, "toolchain": toolchain, "shader_package_id": package["id"],
            "cargo_host_sha256": host_digest, "fresh_cargo_target": True,
            "shader_source": record(Path(package["manifest_path"]).parent / "src/shaders.metal"),
            "outputs": {name: record(outputs[0] / name) for name in ("scene.h", "shaders.metallib")}}


def capture(root, target, output, jobs, environment, expected_fingerprint=None):
    """Build once and atomically retain the exact messages used for selection."""
    if output.exists():
        raise FileExistsError(output)
    if target == "x64glibc":
        configuration = tomllib.loads((root / ".cargo/config.toml").read_text())
        if configuration.get("target", {}).get(TARGETS[target], {}).get("freetype") != {"rustc-link-lib": ["dylib=freetype"]}:
            raise ValueError("the Linux host leaves FreeType out with a Cargo override")
    fingerprint = source_fingerprint(root)
    if expected_fingerprint is not None and fingerprint != expected_fingerprint:
        raise ValueError("host source changed before Cargo build")
    # The Windows recipe pins the toolchain itself; ask it the same question.
    probe = dict(environment, RUSTUP_TOOLCHAIN=RUST) if target == "x64mingw" else environment
    version = subprocess.check_output(["rustc", "--version", "--verbose"], env=probe, text=True)
    if not version.startswith(f"rustc {RUST} ") or "host: " + compiler_host(target) not in version.splitlines():
        raise ValueError(f"host notice evidence requires native Rust {RUST}")
    lock = (root / "Cargo.lock").read_bytes()
    output.parent.mkdir(parents=True, exist_ok=True)
    # Windows compiles C sources through Zig, which records their paths in the
    # archive, so the registry and the build both live somewhere that belongs
    # to neither the checkout nor anyone's home. CI names that place; a
    # developer can name their own.
    if sys.platform == "win32":
        scratch_base = (environment.get("RUNNER_TEMP") or environment.get("ROC_GUI_WINDOWS_BUILD_DIR")
                        or tempfile.gettempdir())
    else:
        scratch_base = environment.get("ROC_GUI_BUILD_DIR") or "/tmp"
    cargo_home = Path(scratch_base) / "roc-gui-cargo-home-v1"
    cargo_home.mkdir(mode=0o755, parents=True, exist_ok=True)
    remaps = []
    for source, destination in ((root.absolute(), "/workspace"), (root.resolve(), "/workspace"),
                                (Path.home().absolute(), "/user-home"), (Path.home().resolve(), "/user-home")):
        flag = f"--remap-path-prefix={source}={destination}"
        if flag not in remaps:
            remaps.append(flag)
    environment = dict(environment, CARGO_HOME=str(cargo_home), RUSTFLAGS="",
                       CARGO_ENCODED_RUSTFLAGS="\x1f".join(remaps))
    apple_tools = macos_toolchain(environment) if target == "arm64mac" else None
    if apple_tools is not None:
        # A release receipt cannot attribute cached shaders to today's tools.
        # Keep this target alive until build_gui has copied the resulting host.
        # Metal records paths from its Cargo output directory inside the
        # compiled shader payload. Keep that directory outside the runner's
        # user home so the distributable archive cannot retain private
        # checkout identity that Apple's strip tool cannot remove.
        scratch = tempfile.TemporaryDirectory(prefix="roc-gui-macos-cargo-")
        # Registering the bound cleanup retains the directory until build_gui
        # has copied the returned host, then removes it when that process exits.
        atexit.register(scratch.cleanup)
        module_cache = Path(scratch.name) / "clang-module-cache"
        module_cache.mkdir()
        xdg_cache = Path(scratch.name) / "xdg-cache"
        xdg_cache.mkdir()
        environment = dict(environment, CARGO_TARGET_DIR=scratch.name,
                           CLANG_MODULE_CACHE_PATH=str(module_cache), XDG_CACHE_HOME=str(xdg_cache))
    with tempfile.TemporaryDirectory(dir=output.parent, prefix=".cargo-evidence-") as temporary:
        stage = Path(temporary) / "evidence"
        stage.mkdir()
        raw_messages_path = Path(temporary) / "cargo.raw.jsonl"
        windows_payload = None
        completed = None
        if target == "x64mingw":
            # The Windows host links through pinned Zig and compiles its shaders
            # with the reviewed FXC, so its own recipe runs Cargo and this
            # capture retains the messages that build emitted.
            from windows_gnu_build import execute as build_windows_host
            # The payload outlives this capture: the caller copies the archive
            # and its resource after the evidence directory is in place, so the
            # build keeps its own scratch until this process exits.
            # The archive keeps the name of the directory it was built in, so
            # the build shares the neutral base chosen for the registry above.
            scratch = tempfile.TemporaryDirectory(prefix="roc-gui-windows-host-", dir=scratch_base)
            atexit.register(scratch.cleanup)
            windows_build = Path(scratch.name) / "build"
            windows_payload, _zig, environment = build_windows_host(
                windows_build, jobs=jobs,
                cargo_target=Path(scratch.name) / "cargo-target",
                extra_env={key: environment[key] for key in
                           ("CARGO_HOME", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")})
            raw_messages = (windows_build / "cargo.jsonl").read_bytes()
            raw_messages_path.write_bytes(raw_messages)
        else:
            with raw_messages_path.open("wb") as messages:
                recipe = (["-p", "roc-gui-host", "--lib", "--release"] if target not in ARTIFACTS else
                          [*(word for name in ARTIFACTS[target] for word in ("-p", name)),
                           "--profile", "web", "--target", TARGETS[target]])
                completed = subprocess.run(["cargo", "build", "--locked", *recipe,
                                           "-j", str(jobs), "--message-format=json-render-diagnostics"],
                                          cwd=root, env=environment, stdout=messages)
            raw_messages = raw_messages_path.read_bytes()
        for line in raw_messages.splitlines():
            if line.startswith(b"{"):
                message = json.loads(line)
                if message.get("reason") == "compiler-message" and message["message"].get("rendered"):
                    print(message["message"]["rendered"], file=sys.stderr, end="")
        if completed is not None:
            completed.check_returncode()
        # A cross-compiled build also compiles packages for the platform the
        # compiler itself runs on: the Windows host's build scripts locate
        # Visual Studio and read the registry through msvc-only crates that a
        # filter on the GNU target prunes, and the page's modules use macros and
        # build scripts of the compiler's system. Cargo's unfiltered answer bounds
        # both platforms, and package selection still comes from what this
        # build actually compiled, each bound to its Cargo.lock identity.
        platform_filter = [] if target in COMPILER_HOSTS else ["--filter-platform", TARGETS[target]]
        raw_metadata = subprocess.check_output(["cargo", "metadata", "--locked", "--format-version=1",
                                                *platform_filter], cwd=root, env=environment)
        if lock != (root / "Cargo.lock").read_bytes():
            raise ValueError("Cargo.lock changed during the host build")
        host_name = next(iter(artifacts(target).values()))[1]
        host = Path(json.loads(raw_metadata)["target_directory"])
        # A cross-compiled build nests its profile under the target triple, and
        # the Windows recipe hands back a copy of what Cargo emitted there.
        host = host / TARGETS[target] / "release" / host_name if windows_payload is not None \
            else host / TARGETS[target] / "web" / host_name if target in ARTIFACTS else host / "release" / host_name
        module = host.with_name(CARGO_MODULES[target]) if target in CARGO_MODULES else None
        emitted = set()
        for line in raw_messages.splitlines():
            if line.startswith(b"{"):
                message = json.loads(line)
                if (message.get("reason") == "compiler-artifact"
                        and not {"staticlib", "cdylib"}.isdisjoint(message["target"]["kind"])):
                    emitted.update(Path(name).resolve() for name in message["filenames"])
        if host.resolve() not in emitted or (module is not None and module.resolve() not in emitted):
            raise ValueError("Cargo emitted a different host path; explicit target overrides require review")
        if windows_payload is not None:
            if (windows_payload / host_name).read_bytes() != host.read_bytes():
                raise ValueError("Windows payload differs from the archive Cargo emitted")
            host = windows_payload / host_name
        if source_fingerprint(root) != fingerprint:
            raise ValueError("host source changed during Cargo build")
        replacements = [(str(root.resolve()), "$WORKSPACE")]
        cargo_home = environment.get("CARGO_HOME")
        if cargo_home:
            replacements.append((str(Path(cargo_home).resolve()), "$CARGO_HOME"))
        if apple_tools is not None or windows_payload is not None:
            replacements.append((str(Path(environment["CARGO_TARGET_DIR"]).resolve()), "$CARGO_TARGET_DIR"))
        replacements.append((str(Path.home().resolve()), "$USER_HOME"))
        replacements.sort(key=lambda item: len(item[0]), reverse=True)
        metadata = sanitized_json(raw_metadata, replacements)
        messages_bytes = sanitized_messages(raw_messages, replacements)
        (stage / "cargo.jsonl").write_bytes(messages_bytes)
        from git_cargo_sources import capture as capture_git_sources
        compiled_ids = {m["package_id"] for line in raw_messages.splitlines() if line.startswith(b"{")
                        for m in [json.loads(line)] if m.get("reason") in ("compiler-artifact", "build-script-executed")}
        git_sources = capture_git_sources(
            [p for p in json.loads(raw_metadata)["packages"] if p["id"] in compiled_ids], stage / "git-sources")
        (stage / "git-sources.json").write_text(json.dumps(git_sources, indent=2) + "\n")
        evidence, selection = derive(metadata, messages_bytes, lock, target,
                                     host.read_bytes(), module_bytes=module.read_bytes() if module is not None else None,
                                     fingerprint=fingerprint, source_root=root, git_sources=git_sources)
        if apple_tools is not None:
            if macos_toolchain(environment) != apple_tools:
                raise ValueError("Mac shader toolchain changed during compilation")
            shaders = macos_shaders(json.loads(raw_metadata), raw_messages,
                                    Path(json.loads(raw_metadata)["target_directory"]), apple_tools,
                                    evidence["host"]["sha256"])
            (stage / "macos.json").write_text(json.dumps(shaders, indent=2) + "\n")
        (stage / "metadata.json").write_bytes(metadata)
        (stage / "Cargo.lock").write_bytes(lock)
        (stage / "evidence.json").write_text(json.dumps(evidence, indent=2) + "\n")
        (stage / "selection.json").write_text(json.dumps(selection, indent=2) + "\n")
        stage.rename(output)
    return host

# Platform linker inputs

This directory holds reviewed recipes and source records for external linker
inputs. Generated objects, libraries, interface stubs, and archives are never
committed; CI builds them independently and publishes content-addressed release
assets with signed build-provenance attestations.

Pre-commit hooks and CI reject staged executables, object files, compiled
libraries, and WebAssembly binaries. Binary application fixtures (such as test
databases or images) are allowed.

## Release layers

Roc GUI separates native build artifacts into three layers:

1. **External linker inputs:** built by one producer per dependency—glibc
   startup files and stubs, LLVM `libunwind`, `libxkbcommon`, the Windows GNU
   runtime and resource object, and generated macOS `.tbd` interfaces.
2. **The native host (`libhost.a`):** built per supported target and
   fingerprinted by host sources, `Cargo.lock`, build configuration, target,
   profile, and toolchain inputs.
3. **The platform bundle:** admits exact released host and external-input
   archives, re-verifies every digest and attestation, runs end-to-end tests,
   and publishes those exact bytes under Roc's content-addressed bundle name.

After Cargo builds `libhost.a`, the host build records the raw digest and runs
the native strip tool solely to remove debug sections that can embed local
paths. A normalization receipt binds the strip tool, flags, raw digest, and
stripped digest, and all downstream tests run against the stripped bytes.

Every lockfile entry records the repository, release, asset name, target,
SHA-256, byte size, producer commit and ref, signing workflow, and recipe
fingerprint. Consumers cache by digest and verify size and SHA-256 on every
download and cache hit. Extraction rejects symlinks, special files, duplicate
or escaping paths, undeclared files, wrong targets, truncated downloads, and
inventory mismatches, and materializes targets atomically.

During local development, you may opt into rebuilding a missing or stale input
from source. A downloaded archive that fails identity, integrity, inventory, or
attestation verification is never silently replaced. Platform releases admit
only locked, published, attested inputs.

## Producer contract

Each recipe pins upstream source archives, build tools, runner identity, and
licenses. Producer CI builds without ambient files in `platform/targets/`,
links and runs a native probe against the extracted candidate, and checks
byte-for-byte reproducibility where the toolchain allows it.

Every produced archive includes a manifest (target, full file inventory, sizes,
and digests), applicable license notices, and required corresponding sources.
Host source companions preserve selected Cargo crate sources, Zig sources, and
build evidence separately from the link archive.

Producer tags and signing workflows are versioned independently of platform
releases. Updating a producer publishes a new content-addressed release;
adopting it in `roc-gui` is a separate lockfile review, so ordinary host or
platform changes never alter external dependency identities.

Release workflows upload the full inventory to a draft release, verify every
file, attach signed provenance attestations, and publish once without reusing
tags or asset names. Consumer size and digest checks catch tampering even
independently of that policy. Attestations prove which workflow and commit
built a given archive; lockfiles, digest verification, and native probes remain
independent checks.

## Dependency recipes

- `windows-gnu-runtime.json`: MinGW startup, compiler runtime, unwinding,
  UBSan, and UCRT import producer (Windows provides the DLLs at runtime).
- `xkbcommon.json`: Linux `libxkbcommon` interface producer.
- `glibc.json`: Linux startup objects and `libc`/`libm` link stubs (the OS
  provides glibc at runtime).
- `unwind.json`: Independently built LLVM `libunwind.a`.
- [`macos-interfaces/`](macos-interfaces/README.md): Project-generated macOS
  `.tbd` interface producer.

Having a producer recipe does not by itself make a target supported. A target
is supported only when its host, platform header, linker inputs, native
behavior, specifications, release admission, and documentation are all
complete.

## Contributor workflow

Update the recipe or catalog, its unit tests, and its workflow path filters
together. Run producer tests and native probes before publishing. Publish from
the default branch, then adopt the new release in a separate PR using the
generated lock candidate. Never copy build outputs into Git.

Before editing any macOS symbol or library entry, read the
[macOS interfaces guide](macos-interfaces/README.md).

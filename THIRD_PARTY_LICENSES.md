# Third-party notices

This repository does not commit generated linker inputs or host archives.
External inputs and `libhost.a` are built by independent CI producers, published
as content-addressed release assets with signed provenance, and admitted
through reviewed locks that record their exact identities, hashes, and sizes.

- glibc and admitted Linux sources: see `dependencies/glibc/`, and
  `third_party/licenses/glibc/` for the notices that glibc collects. Zig, which
  builds them, and LLVM have theirs in `third_party/licenses/unwind/`.
- LLVM libunwind and its Zig distribution: see `third_party/licenses/unwind/`.
- xkbcommon: see `third_party/licenses/xkbcommon/`.
- The Windows GNU runtime -- MinGW-w64 startup and CRT support, Zig's compiler
  runtime and C library shims, LLVM libunwind, the UBSan runtime, and the UCRT
  import libraries: its notices, including the MinGW-w64 public-domain
  disclaimer, ship with the linker-input release and in a platform bundle under
  `third-party/x64mingw/licenses/`.
- The Windows host's `windows-imports.lib` is generated for each host build by
  Zig's LLVM `dlltool` from a module-definition file of DLL and export names.
  It holds only those names and the import records `dlltool` writes; it
  contains no Microsoft or SDK code. The names come from the host's own
  compiler output of the `windows` and `windows-sys` crates (MIT or
  Apache-2.0), the `windows-targets` import libraries (MIT or Apache-2.0), and
  Zig's bundled MinGW-w64 definitions (public domain).
- GPUI-derived host code: see `third_party/licenses/LICENSE-GPUI`.
- GPUI, and the forks of `calloop` and `khronos-egl` that it asks Linux
  applications to use: Cargo fetches them from
  <https://github.com/zed-industries> at the exact revisions in `Cargo.toml` and
  `Cargo.lock`. GPUI is licensed under Apache-2.0; see each crate's own license file.
- IBM Plex Sans and Lilex, which the web build copies from GPUI's pinned source with
  their licenses: SIL Open Font License 1.1.
- Documentation fonts are supplied by the locked `roc-docs` utility. Its
  bundled notices are available through `roc-docs --licenses` and the shared
  tools release's `roc-docs-LICENSES.txt`. Generated sites carry the SIL Open
  Font License 1.1 notices for Space Grotesk and Plus Jakarta Sans under
  `_roc-docs/fonts/` beside the font files.
- Lucide icons in some examples: see the `NOTICE.md` beside each
  `examples/*/icons/` directory, which records every file's source URL and
  licence. Lucide is licensed under the ISC License, whose text is at
  `third_party/licenses/lucide/LICENSE`; the files derived from Feather carry
  the MIT License as well. Each file's notice states how it was changed.

Dependency producer archives carry the notices applicable to their payload and
the corresponding sources required by their redistribution terms. Host releases
carry a hash-indexed inventory of every compiled Cargo package, its original
notices and declarations, pinned Rust and Zig toolchain notices, and a separately
attested source companion containing the exact selected crate and Zig sources.
The host receipt retains the raw Cargo archive digest and separately records the
native strip tool, arguments, input digest, and output digest used to remove
debug paths before publication.

The released platform bundle retains external dependency notices and source
payloads under `third-party/<artifact>/`, retains each host's notice payload, and
includes the reviewed linker-input lock. Host `NOTICE.json` identifies the exact
source-companion asset and digest, published in the same platform release.

The generated macOS interfaces contain linking metadata created
from the repository's reviewed catalog. Their producer does not read, copy, or
modify Apple SDK headers, TBDs, or framework binaries. See
[`dependencies/macos-interfaces/PROVENANCE.md`](dependencies/macos-interfaces/PROVENANCE.md).

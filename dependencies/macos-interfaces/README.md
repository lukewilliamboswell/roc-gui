# Generated macOS linker interfaces

Roc GUI generates the minimal `.tbd` linker stubs needed to link its compiled
host against system libraries supplied by macOS at runtime. These stubs are
generated from our reviewed [`interfaces.json`](interfaces.json) catalog and
[`PROVENANCE.md`](PROVENANCE.md)—never extracted from macOS or Xcode.

## Permitted and prohibited inputs

The generator reads only the committed catalog and provenance statement. It
never reads Apple SDK headers, `.tbd` files, framework binaries, dylibs, object
files, symbol tables, generated SDK metadata, or other installed macOS
software. None of those files may supply symbols, library ownership, install
names, reexports, or availability data to the catalog.

Permitted sources are kept strictly separate by role:

- **Public Apple developer documentation** may establish exact symbol spelling
  and public API declarations.
- **Identified public open-source code** (with recorded repository, pinned
  commit, file path, and declaration) may establish runtime ABI or library
  ownership.
- **Community FFI bindings and GPUI source** explain why the host references a
  symbol, but do not prove which system library owns it.
- **Project-built `libhost.a`** may be inspected only to list unresolved symbol
  references. It does not prove library ownership, reachability after dead
  stripping, public API status, weak-link behavior, or eligibility for the
  catalog.

Installed macOS tools may run final links and execute built applications during
validation. That tests our generated stubs against the OS runtime; it never
feeds data back from installed Apple software into the catalog.

## Catalog and offline generation

Every symbol entry in `interfaces.json` records its owning library and evidence
URL/commit, and every library entry records its install path and public or
open-source evidence. Ownership is reviewed symbol by symbol—never inferred from
prefixes, framework names, or bulk archive scans.

If the host requires a symbol missing from the catalog, linking or launching
reports the missing symbol name. Treat that name solely as a pointer for manual
research, never as an automatic edit to `interfaces.json`.

`scripts/build_macos_stubs.py` deterministically emits TAPI v4 YAML offline
from `interfaces.json` and writes a manifest binding the catalog, generator,
provenance file, target, and output hashes. `scripts/build_macos_interfaces.py`
packages the result as an independent external-input release; `libhost.a` is
not part of the archive's identity.

The TAPI text format is openly implemented by
[LLVM's TextAPI reader and writer](https://www.llvm.org/docs/doxygen/TextStub_8cpp_source.html).
Generated `.tbd` files contain only target architecture, install names,
reexports, and required symbol names. macOS supplies every implementation at
runtime.

## Reviewing a catalog change

1. Build `libhost.a` solely from Roc GUI and its reviewed open-source
   dependencies.
2. Link maintained applications against `libhost.a` and the current catalog to
   list unresolved symbols.
3. For each symbol you propose adding, establish its exact declaration and
   owning library from permitted public documentation or open-source code,
   recording exact URLs and pinned revisions.
4. Edit and review `interfaces.json` manually. Never populate entries from
   symbol prefixes, linker diagnostics, or installed SDK files.
5. Run the offline generator and its unit tests.
6. Final-link every maintained Roc GUI application with the host and candidate
   stubs, then run all specifications and the native GPUI smoke test.

If ownership evidence is unavailable for a missing symbol, leave it out of the
catalog until verified evidence exists.

## Release and consumer admission

macOS interfaces ship as an independently versioned external dependency. The
producer builds the archive offline from committed inputs, validates it by
linking and running against a compatible host, records validation evidence,
attaches a signed build-provenance attestation, and publishes a
content-addressed release without reusing tags or asset names. Host validation
does not make `libhost.a` an input to the interface archive.

Consumers admit the exact release pinned in `link-inputs.lock.json` and check
its repository, signing workflow, source commit, size, SHA-256, manifest, and
target. Platform release builds validate those exact bytes via native final
links, specifications, and runtime smoke tests before publishing without
rebuilding.

# Generated macOS linker interface provenance

Roc GUI generates these `.tbd` files from scratch as minimal text descriptions
of selected symbol names, library install paths, reexports, and target
architecture. Their sole purpose is linking the independently compiled Roc GUI
host to system libraries supplied by macOS at runtime.

The reviewed `interfaces.json` catalog records the evidence behind every entry,
restricted strictly to publicly available developer documentation and
identified public open-source declarations at pinned commits. Generation runs
offline from the committed catalog.

The generator never reads, copies, or modifies Apple SDK headers, `.tbd` files,
framework binaries, dylibs, object files, symbol tables, generated SDK
metadata, or other installed macOS software. The published interface archive
redistributes no Apple SDK files or framework implementations.

The independently compiled `libhost.a` is inspected only to inventory
unresolved references and later to validate generated candidates. An archive
reference does not prove library ownership, public API status, weak-link
behavior, or final-link reachability, so archive scans never populate
`interfaces.json` automatically; every entry requires reviewed public or
open-source evidence.

The producer reads only `interfaces.json`, the generator script, and this
provenance statement, recording their identities and every output file hash in
its manifest. Native final-link and runtime checks test candidates against a
source-matched host and macOS without deriving any interface data from
installed Apple software. Host identity is validation evidence only, not part
of the interface archive's identity.

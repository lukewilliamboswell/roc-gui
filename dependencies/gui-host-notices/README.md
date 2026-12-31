# Supplemental upstream crate notices

Some crates published to crates.io omit license or notice files that exist in
their upstream Git repositories. `manifest.json` stores original notice files
fetched from the exact Git commit recorded in each crate's
`.cargo_vcs_info.json`, binding the crate archive checksum, commit hash,
upstream URL, and retained notice hash. Deduplicated notice files live in
`texts/`; no copyright holder names or dates are ever synthesized.

The notice collector verifies each crate archive against `Cargo.lock`, reads
its VCS commit metadata, and rejects supplements tied to any different commit
or archive hash. Collection reads only the retained files in this directory and
makes no network requests. Bumping a crate version never reuses an older notice
record automatically.

These supplements are part of the host-source fingerprint. They assist license
review but do not form a complete license inventory on their own: crates
without standalone notice files, notices inside source comments, and
compiler/runtime notices must still be accounted for separately. Retaining
original crate archives preserves upstream sources without automatically
clearing unresolved notice gaps.

`toolchains.json` pins official Rust distributions (for standard-library
copyright reports and licenses) and the official Zig source archive (for its
license and source notices). These are review inputs, not a claim that every
file in the toolchain is linked into the host. The toolchain collector checks
distribution hashes and preserves exact notice bytes.

`review.json` points to original source files and upstream declarations for
crates whose published archives lack standalone notice files, binding the crate
checksum, published Git commit, and selected file hashes. `declarations/` keeps
selected upstream text declarations, while source files are extracted from
verified crate archives instead of committed here. Running the collector with
`--review` regenerates this evidence without altering `missing_notice_files`.

Review categories classify evidence rather than granting publication approval:

- `original_source_notices`: license or copyright headers found in original
  source files.
- `original_license_reference`: an upstream declaration referencing standard
  license terms without including the full text.
- `metadata_only_in_reviewed_archive`: Cargo manifest license metadata with no
  other notice text present in the published archive.
- `upstream_apple_sdk_caveat`: an upstream repository's own note regarding
  SDK-derived code. Evaluate this specifically for macOS without extending it
  into a Linux or Windows rule.

A missing standalone notice file does not automatically block publication.
Release packaging must preserve original notices and declarations, clearly
label any separately supplied standard license texts, and account for each
target's actual dependencies without inventing copyright attributions.

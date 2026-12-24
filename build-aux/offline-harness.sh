#!/usr/bin/env bash
# Compile and run the unit tests of the modules that need no external crate, with only `rustc`.
# For sandboxes without crates.io / git access, where `cargo test` cannot even resolve dependencies.
# It does NOT replace `cargo test`: engines, ldiff, http and the integration tests are not covered.
# Covered: error, fsutil, layout, version, validate, game, state, dirty, journal, preload, localfile.
# Stubs: libc (statvfs only), tempfile (tempdir only), thiserror (error.rs is rewritten on the fly).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
H="$ROOT/build-aux/harness"
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
MODULES="fsutil layout version validate game state dirty journal preload localfile"

rustc --edition 2024 --crate-type rlib --crate-name libc -o "$OUT/liblibc.rlib" "$H/fake/libc/lib.rs"
rustc --edition 2024 --crate-type rlib --crate-name tempfile -o "$OUT/libtempfile.rlib" "$H/fake/tempfile/lib.rs"
mkdir -p "$OUT/crate"
python3 "$H/prep.py" "$ROOT" "$OUT/crate" $MODULES
rustc --edition 2024 --test --crate-name harness "$OUT/crate/src/lib.rs" \
  --extern libc="$OUT/liblibc.rlib" --extern tempfile="$OUT/libtempfile.rlib" -o "$OUT/harness"
"$OUT/harness" | tail -n 3

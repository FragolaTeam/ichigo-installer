#!/usr/bin/env bash
# One command to validate a change. Pick the lane that fits what the machine can do:
#   quick   (default) architecture rules + their self-test + rustfmt. No network, under a second.
#   offline quick + unit tests of the dependency-free modules (rustc only). For sandboxes
#           where `cargo` cannot download crates. Weaker than `full`: say so when you report.
#   full    fmt, clippy -D warnings, cargo test (all targets). What CI runs. Needs crates.io + git.
set -euo pipefail
cd "$(dirname "$0")/.."
lane=${1:-quick}

quick() {
  python3 build-aux/check-contracts.py
  python3 build-aux/check-contracts.py --self-test
  rustfmt --edition 2024 --check src/lib.rs src/bin/*.rs tests/*.rs
}

case "$lane" in
  quick) quick ;;
  offline) quick; build-aux/offline-harness.sh ;;
  full)
    python3 build-aux/check-contracts.py
    cargo fmt --all -- --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked
    ;;
  *) echo "usage: build-aux/check.sh [quick|offline|full]" >&2; exit 2 ;;
esac
echo "check.sh $lane: ok"

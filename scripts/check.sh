#!/usr/bin/env bash
# Full local check, same as CI: fmt, clippy, tests.
# Usage: scripts/check.sh          (formats in place)
#        scripts/check.sh --ci     (fails on unformatted code instead)
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ "${1:-}" == "--ci" ]]; then
  cargo fmt --all -- --check
else
  cargo fmt --all
fi
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

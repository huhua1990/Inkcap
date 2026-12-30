#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Inspect the binaries' dependency graph before selecting workspace test targets.
base_tree="$(cargo tree --locked -p inkcap-app -p inkcap-rec -e normal --prefix none --format '{p} [{f}]')"
if grep -E '^inkcap-(share|clipboard) |^inkcap-.*\[[^]]*(lan-share|clipboard)' <<< "$base_tree" >&2; then
  echo "Base unexpectedly enables an optional module" >&2
  exit 1
fi

# Selecting inkcap-share itself activates inkcap-core/lan-share through feature unification.
cargo test --locked --workspace --exclude inkcap-clipboard --exclude inkcap-share
cargo test --locked --workspace --exclude inkcap-share --features inkcap-app/clipboard
cargo test --locked --workspace --exclude inkcap-clipboard --features inkcap-app/lan-share,inkcap-rec/lan-share
cargo test --locked --workspace --features inkcap-app/full,inkcap-rec/full

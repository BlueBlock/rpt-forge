#!/usr/bin/env bash
# Package / dry-run / publish all publishable crates in the rpt-forge workspace using Cargo's
# native workspace topological publishing (`cargo publish --workspace`, Rust 1.90+).
#
# Usage:
#   scripts/publish-crates.sh              # default: dry-run (`cargo publish --workspace --dry-run`)
#   scripts/publish-crates.sh --execute    # actually publish to crates.io (requires `cargo login` or CARGO_REGISTRY_TOKEN)
set -euo pipefail

cd "$(dirname "$0")/.."

mode="dry-run"
extra_args=()
for arg in "$@"; do
  case "$arg" in
    --dry-run) mode="dry-run" ;;
    --execute) mode="execute" ;;
    *) extra_args+=("$arg") ;;
  esac
done

manifest=$(awk '
  /^\[/ { in_table = ($0 == "[workspace.package]"); next }
  in_table && /^version[[:space:]]*=/ {
    match($0, /"[^"]*"/); print substr($0, RSTART + 1, RLENGTH - 2); exit
  }
' Cargo.toml)

bash scripts/check-release-version.sh "v${manifest}"
bash scripts/check-workspace-deps.sh

if [[ "$mode" == "dry-run" ]]; then
  echo "Dry-running crates.io publish for rpt-forge v${manifest} (all publishable workspace crates)..."
  cargo publish --workspace --dry-run "${extra_args[@]}"
else
  echo "Publishing rpt-forge v${manifest} to crates.io (all publishable workspace crates)..."
  cargo publish --workspace "${extra_args[@]}"
fi

#!/usr/bin/env bash
# Build `crates/rpt-wasm` for wasm32-unknown-unknown and generate Node.js + Web JS/TS bundles
# under `packages/rpt-forge-wasm/dist/`.
#
# Automatically reads the pinned `wasm-bindgen` version from `Cargo.lock` so CLI and crate versions
# stay synchronized across Dependabot bumps.
set -euo pipefail

cd "$(dirname "$0")/.."

wb_version=$(awk '
  /^\[\[package\]\]$/ { in_pkg = 1; name = ""; next }
  in_pkg && /^name = "wasm-bindgen"$/ { name = "wasm-bindgen"; next }
  in_pkg && name == "wasm-bindgen" && /^version = / {
    match($0, /"[^"]*"/); print substr($0, RSTART + 1, RLENGTH - 2); exit
  }
' Cargo.lock)

if [[ -z "$wb_version" ]]; then
  echo "error: could not determine wasm-bindgen version from Cargo.lock" >&2
  exit 1
fi

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  cat >&2 <<EOF
error: \`wasm-bindgen\` CLI is not installed.
Install the exact matching version from Cargo.lock:
  cargo install --locked wasm-bindgen-cli --version ${wb_version}
EOF
  exit 1
fi

installed_version=$(wasm-bindgen --version | awk '{print $2}')
if [[ "$installed_version" != "$wb_version" ]]; then
  cat >&2 <<EOF
error: wasm-bindgen CLI version (${installed_version}) does not match Cargo.lock (${wb_version}).
Install the matching version:
  cargo install --locked wasm-bindgen-cli --version ${wb_version}
EOF
  exit 1
fi

echo "Building rpt-wasm (wasm32-unknown-unknown, release)..."
cargo build --target wasm32-unknown-unknown --release -p rpt-wasm

wasm_file="target/wasm32-unknown-unknown/release/rpt_wasm.wasm"
out_root="packages/rpt-forge-wasm/dist"
rm -rf "${out_root}"
mkdir -p "${out_root}/node" "${out_root}/web"

echo "Generating Node.js bindings (wasm-bindgen ${wb_version})..."
wasm-bindgen "${wasm_file}" --target nodejs --out-dir "${out_root}/node"

echo "Generating Web ESM bindings (wasm-bindgen ${wb_version})..."
wasm-bindgen "${wasm_file}" --target web --out-dir "${out_root}/web"

echo "Built WASM bundles under ${out_root}/:"
ls -lh "${out_root}/node/rpt_wasm_bg.wasm" "${out_root}/web/rpt_wasm_bg.wasm"

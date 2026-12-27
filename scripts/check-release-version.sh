#!/usr/bin/env bash
# Release guard: a version tag must name the version the binaries were built from.
#
# The manifest is the single source of truth — `[workspace.package] version` in the root Cargo.toml,
# inherited by every crate and compiled into the binaries as CARGO_PKG_VERSION. A git tag only names
# a commit, so it is checked here rather than injected into the build: `rpt --version` then says the
# same thing whether the binary came from a release, a checkout or `cargo install`.
#
# Usage: scripts/check-release-version.sh [vX.Y.Z]   (defaults to $GITHUB_REF_NAME in CI)
set -euo pipefail

cd "$(dirname "$0")/.."

tag="${1:-${GITHUB_REF_NAME:-}}"
if [[ -z $tag ]]; then
  echo "usage: scripts/check-release-version.sh vX.Y.Z" >&2
  exit 2
fi

# The version from the [workspace.package] table, ignoring a `version` key in any other table.
manifest=$(awk '
  /^\[/ { in_table = ($0 == "[workspace.package]"); next }
  in_table && /^version[[:space:]]*=/ {
    match($0, /"[^"]*"/); print substr($0, RSTART + 1, RLENGTH - 2); exit
  }
' Cargo.toml)

if [[ -z $manifest ]]; then
  echo "error: no version in [workspace.package] of Cargo.toml" >&2
  exit 1
fi

fail=0

if [[ $tag != "v$manifest" ]]; then
  cat >&2 <<EOF
error: release tag does not match the manifest version
  tag:      $tag
  manifest: $manifest  ([workspace.package] version in Cargo.toml)

Tag the release as 'v$manifest', or bump [workspace.package] version to match the tag and re-tag.
EOF
  fail=1
fi

# The single source only holds if every member inherits it; a literal version in a member manifest
# would ship one binary reporting something else while this check still passed.
for m in crates/*/Cargo.toml apps/*/Cargo.toml; do
  if ! grep -q '^version\.workspace = true$' "$m"; then
    echo "error: $m does not inherit the workspace version (want 'version.workspace = true')" >&2
    fail=1
  fi
done

# Every publishable internal path dependency in [workspace.dependencies] must also pin the same
# version so `cargo publish` stays synchronized with `[workspace.package] version`.
while IFS= read -r line; do
  dep_name=$(printf '%s\n' "$line" | awk '{print $1}')
  # Skip dev-only unpublished crates (kept path-only so Cargo strips them on package/publish).
  if [[ $dep_name == "rpt-test-support" ]]; then
    continue
  fi
  if ! printf '%s\n' "$line" | grep -q "version = \"${manifest}\""; then
    echo "error: [workspace.dependencies] '$dep_name' must declare version = \"$manifest\" alongside its path" >&2
    fail=1
  fi
done < <(awk '
  /^\[workspace\.dependencies\]/ { in_table = 1; next }
  /^\[/                          { in_table = 0 }
  in_table && /path[[:space:]]*=[[:space:]]*"crates\// { print }
' Cargo.toml)

# Keep the companion JS/WASM package manifest locked to the workspace version as well.
if [[ -f packages/rpt-forge-wasm/package.json ]]; then
  if ! grep -q "\"version\"[[:space:]]*:[[:space:]]*\"${manifest}\"" packages/rpt-forge-wasm/package.json; then
    echo "error: packages/rpt-forge-wasm/package.json version does not match workspace version $manifest" >&2
    fail=1
  fi
fi

if ((fail)); then
  exit 1
fi

echo "release version ok: tag $tag matches [workspace.package] version $manifest"

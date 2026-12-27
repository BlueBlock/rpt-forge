# Security Policy

## Supported Versions

Security fixes are applied to the `main` branch and included in the latest tagged release.

| Version | Supported |
| --- | --- |
| Latest release / `main` | Yes |
| Older releases | No |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues.**

Instead, report them privately using GitHub Security Advisories:

- [Report a vulnerability](https://github.com/BlueBlock/rpt-forge/security/advisories/new)

Please include as much of the following as you can:

- The affected crate or binary (`rpt`, `rpt-render`, `rpt-mcp`, `rpt-viewer`, or library crate) and version/commit.
- A clear description of the issue and its security impact.
- Minimal reproduction steps (for example, a sanitized `.rpt` file, formula snippet, or CLI invocation).

You can expect an initial acknowledgement within 5 business days and updates as the issue is investigated and resolved.

## Scope

Security reports are especially welcome for:

- **Untrusted `.rpt` parsing** — panics, unbounded memory/CPU consumption (zip/decompression bombs, pathological record trees), or logic flaws in `rpt-reader` / `metafile`.
- **Formula evaluation** — resource exhaustion or unexpected host interaction in `rpt-formula`.
- **Data & rendering pipelines** — SQL/connection handling in `rpt-db-*` / `rpt-query`, path traversal, or malformed output generation.
- **MCP server & CLIs** — unintended file access or input handling issues in `rpt-mcp`, `rpt-cli`, `rpt-render-cli`, or `rpt-viewer`.
- **Release & supply-chain integrity** — build, dependency, or distribution issues.

## Verifying Release Artifacts

Official release archives published on GitHub Releases include `.sha256` checksums, a workspace SPDX SBOM (`rpt-forge-vX.Y.Z.spdx.json`), SLSA build provenance attestations, and signed SBOM attestations. You can verify an archive before running it with the GitHub CLI:

```sh
# Verify SLSA build provenance
gh attestation verify rpt-forge-vX.Y.Z-<target>.tar.gz --repo BlueBlock/rpt-forge

# Verify the signed SPDX SBOM attestation
gh attestation verify rpt-forge-vX.Y.Z-<target>.tar.gz --repo BlueBlock/rpt-forge \
  --predicate-type https://spdx.dev/Document
```

## Ownership & Supply-Chain Stewardship

I maintain **rpt-forge** independently and make the following public commitments regarding long-term ownership and release integrity:

- **Not for sale / no silent handoffs:** I will never quietly sell, monetize, or transfer ownership of this repository, its `crates.io` packages, its GHCR container namespace (`ghcr.io/blueblock/rpt-forge`), or its release pipelines.
- **Public advance notice:** Before adding another maintainer with commit or release access, or transferring ownership, I will announce the change publicly in a pinned GitHub issue and in release notes ahead of time.
- **Archive cleanly over unvetted handover:** If I ever step away without a vetted, publicly announced successor, I will archive the repository cleanly so anyone can inspect and fork it openly rather than handing control to an unknown third party.
- **Verifiable releases & signed provenance:** Official release archives and multi-arch container images are built exclusively in GitHub Actions CI with `.sha256` checksums, SPDX SBOMs, and SLSA build provenance attestations (never uploaded manually). New commits and release tags are cryptographically SSH-signed (`Verified` on GitHub). For strict immutability in production, pin container images by immutable `@sha256:` digest (for example `ghcr.io/blueblock/rpt-forge@sha256:...`).

## Summary

<!-- Briefly describe what changed and why. Link related issues (e.g. `Fixes #123`). -->

## Clean-Room & Licensing Attestation

- [ ] This contribution is original clean-room work — not derived from non-public SAP / Crystal Reports source code, internal specifications, leaked materials, or decompiled proprietary binaries (see [CONTRIBUTING.md](https://github.com/BlueBlock/rpt-forge/blob/main/CONTRIBUTING.md#clean-room--legal-policy)).
- [ ] I have the legal right (including any required employer permission) to contribute this work under the repository's license (`MPL-2.0`, or `MIT OR Apache-2.0` for `crates/metafile`), and any sample `.rpt` fixtures contain no credentials, PII, or proprietary customer data.

## Verification

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] `cargo test --all-features`
- [ ] `bash scripts/check-workspace-deps.sh`
- [ ] `bash scripts/check-error-handling.sh`
- [ ] If baselines changed (`RPT_BLESS=1`), every diff was reviewed and is intentional
- [ ] If dependencies changed, `THIRD-PARTY-NOTICES.md` was refreshed (`bash scripts/gen-third-party-notices.sh --check`)
- [ ] Relevant documentation under `docs/` or `README.md` was updated

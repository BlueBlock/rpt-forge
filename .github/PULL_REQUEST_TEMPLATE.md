## Summary

<!-- Briefly describe what changed and why. Link related issues (e.g. `Fixes #123`). -->

## Verification

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] `cargo test --all-features`
- [ ] `bash scripts/check-workspace-deps.sh`
- [ ] `bash scripts/check-error-handling.sh`
- [ ] If baselines changed (`RPT_BLESS=1`), every diff was reviewed and is intentional
- [ ] If dependencies changed, `THIRD-PARTY-NOTICES.md` was refreshed (`bash scripts/gen-third-party-notices.sh --check`)
- [ ] Relevant documentation under `docs/` or `README.md` was updated

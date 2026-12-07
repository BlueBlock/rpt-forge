# Contributing to rpt-forge

Thanks for your interest in improving **rpt-forge**. This document covers how to build, test, and structure changes in
the workspace.

> **Security issues:** Please do not open a public issue for security vulnerabilities. Follow [SECURITY.md](SECURITY.md)
> to report them privately via GitHub Security Advisories.

## Getting started

You need a Rust toolchain (the minimum supported version is **1.92**). Then:

```sh
cargo build                                                  # build the workspace
cargo test                                                   # run the test suite
cargo fmt --all                                              # format
cargo clippy --all-targets --all-features -- -D warnings     # lint (CI fails on warnings)

# Two guards CI also runs, for rules clippy cannot express:
bash scripts/check-workspace-deps.sh     # no bare per-crate version of a workspace dependency
bash scripts/check-error-handling.sh     # no discarded parse diagnostics; no double-printed causes
```

The workspace forbids `unsafe` code (`unsafe_code = "forbid"` in the workspace lints; narrow Windows FFI boundaries live
exclusively in `rpt-render-winprint`, `rpt-text-directwrite`, `rpt-db-odbc`, and `rpt-viewer` where Win32/COM/ODBC APIs
require them). Keep all portable library crates 100% safe Rust.

## Workspace layout

The workspace has **33 members** (27 library crates under `crates/`, 6 binaries under `apps/`). See
[`docs/project/codebase.md`](docs/project/codebase.md) for the complete crate map; the core layers are:

| Layer | Crates | Role |
|---|---|---|
| **Reader & Model** | `rpt-reader`, `rpt-model`, `rpt-json`, `rpt-kdl` | Pure I/O `.rpt` decoder/re-encoder, format-neutral pure-data semantic model, exhaustive JSON regression surface, and sparse KDL exporter. |
| **Formula Engine** | `rpt-formula`, `rpt-format-value` | Standalone Crystal & Basic syntax lexer, parser, validator, 3-pass bytecode VM, UFL registry, and locale-aware value formatting. |
| **Data & Query** | `rpt-data`, `rpt-query`, `rpt-db-postgres`, `rpt-db-sqlite`, `rpt-db-mssql`, `rpt-db-odbc`, `rpt-db-xml`, `rpt-db-json` | Record selection, sorting, grouping, summaries, SQL generation, and pluggable `RowSource` adapters (saved data, live DBs, XML/XSD, JSON/CSV). |
| **Layout & Text** | `rpt-layout`, `rpt-pages`, `rpt-text`, `rpt-text-directwrite`, `metafile`, `rpt-render` | Banded paginator, charts, cross-tabs, vector metafile playback (EMF/WMF/EMF+), text shaping, backend-agnostic Page IR, and the `ReportDocument` orchestrator. |
| **Output Backends** | `rpt-render-pdf`, `rpt-render-svg`, `rpt-render-csv`, `rpt-render-xlsx`, `rpt-render-winprint`, `rpt-render-util` | `PageBackend` targets: PDF (with PDF/A & PDF/UA-1), SVG/HTML, CSV/TSV/JSON, XLSX, and native Windows GDI printing. |
| **Applications** | `rpt-cli` (`rpt`), `rpt-render-cli` (`rpt-render`), `rpt-viewer`, `rpt-mcp`, `meridian-seed`, `solstice-seed` | Inspection/hygiene CLI, headless PDF renderer CLI, native Windows desktop viewer, stdio MCP server, and deterministic fixture seed generators. |

**The boundaries are load-bearing:**

1. **Stored facts vs. derived values:** If a value is read directly from the file, decode it in `rpt-reader`. If a value
   is *computed or inferred* (not present in the bytes), compute it on demand in the consumer that needs it — never as a
   stored field on an `rpt-model` struct, and never in `rpt-json`. Keeping derivation out of `json-dump` is what makes a
   baseline diff mean "the decode changed".
2. **Reader vs. render pipeline:** Pipeline crates depend on `rpt-model` (pure data, WASM-safe), never on `rpt-reader`.
   Only the `rpt-render` facade links `rpt-reader`.
3. **Portable core vs. native adapters:** Live DB drivers and Windows-native crates sit behind traits (`RowSource`,
   `TextLayout`, `PageBackend`) so the portable pipeline compiles cleanly for `wasm32-unknown-unknown`.

## The `.rpt` format

`.rpt` is an undocumented, encrypted binary format. If you're working on decoding, start with the documentation in
[`docs/`](docs/):

- [Format overview](docs/format/01-overview.md), [container](docs/format/02-container.md),
  [stream decoding](docs/format/03-stream-decoding.md), [record tree](docs/format/04-record-tree.md),
  [saved data](docs/format/05-saved-data.md), and [semantic model](docs/reader/01-semantic-model.md) explain the pipeline
  end to end.
- The [block catalog](docs/format/06-block-catalog.md) and [support matrix](docs/reader/02-support-matrix.md) describe
  each decoded record type and what is and isn't supported.

## Tests and baselines

Run the full workspace suite with `cargo test --all-features`. Key regression harnesses:

- **L1 Decode baselines (`apps/rpt-cli/tests/json_baseline.rs`):** Runs `rpt json-dump` over every committed sample
  report under `tests/fixtures/reports/`, `tests/meridian/`, and `tests/solstice/` and diffs against committed
  baselines. Output is deterministic and platform-independent.
  ```sh
  cargo test -p rpt-cli --test json_baseline
  RPT_BLESS=1 cargo test -p rpt-cli --test json_baseline   # when a decode change is intentional
  ```
- **L2–L4 Render baselines (`crates/rpt-render/tests/`):** Dataset, typography Page IR, PDF content-stream, and PDF
  artifact checks (all hermetic), plus the PostgreSQL-backed Meridian & Solstice Page IR suite (`postgres_fixtures`, run
  via `docker compose up -d --wait` and `RPT_DB_URL=postgres://rpt:rpt@localhost:55432/rptfixtures`). See
  [`docs/project/building.md`](docs/project/building.md#tests-and-the-four-layers).
- **Backends, MCP & Viewer:** `cargo test -p rpt-mcp`, `cargo test -p rpt-render-svg -p rpt-render-xlsx -p rpt-render-csv`,
  and on Windows `cargo test -p rpt-viewer -p rpt-render-winprint -p rpt-text-directwrite -p rpt-db-odbc`.

Only commit baseline changes you can explain. A mismatch prints a unified diff showing exactly which lines changed —
always review the diff before blessing.

## Adding dependencies & third-party notices

- Declare shared dependencies once in root `[workspace.dependencies]` and inherit them via `{ workspace = true }`.
- Whenever dependencies are added, removed, or bumped, regenerate `THIRD-PARTY-NOTICES.md` with
  `bash scripts/gen-third-party-notices.sh` (requires `cargo-about`). CI checks `--check` before creating a release.

## Adding test fixtures

Only add **publicly available** sample reports as fixtures or synthetic reports that you authored yourself. Never commit
reports containing credentials, PII, or proprietary customer data.

## Clean-Room & Legal Policy

**rpt-forge** is an independent clean-room implementation. To protect the project and its contributors from trade-secret
contamination and copyright claims, **all contributions must follow these rules**:

1. **Clean-room sources only:** Contributions must be original work derived solely from publicly available
   documentation, black-box observation of legitimately obtained `.rpt` files and their outputs, and clean-room
   specifications.
2. **No access to non-public proprietary internals:** Do **not** submit code, documentation, or format knowledge to
   affected subsystems if you have had access to non-public SAP / BusinessObjects Crystal Reports source code, internal
   format specifications, proprietary debugging symbols, or NDA-restricted internals — whether as a current or former
   employee, contractor, partner, or via leaked materials.
3. **No tainted code or proprietary assets:** Never submit code copied from or derived from decompilations or
   disassemblies of proprietary binaries, leaked source code, or third-party proprietary assets (DLLs, commercial fonts,
   or private/restrictively licensed `.rpt` files).
4. **Conflict disclosure:** If you are currently employed by SAP SE (or an affiliate/contractor working on Crystal
   Reports or closely related reporting engines), please disclose any potential conflict before contributing to `.rpt`
   parsing or engine internals, and confirm that you have both **zero access** to Crystal Reports internal sources and
   any **employer approval** required to contribute.
5. **Licensing & right to contribute:** Unless explicitly stated otherwise, every contribution intentionally submitted
   for inclusion is licensed under **MPL-2.0** (or dual-licensed under **MIT OR Apache-2.0** for contributions to
   [`crates/metafile`](crates/metafile)). By opening a pull request, you certify — consistent with the
   [Developer Certificate of Origin (DCO 1.1)](https://developercertificate.org/) — that you created the contribution or
   have the legal right (including any required employer permission) to submit it under the project's license.
   Commit sign-offs (`git commit -s` / `Signed-off-by:`) are encouraged.

## Pull requests

- Keep changes focused; one logical change per PR.
- Ensure `cargo fmt --all --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-features`,
  and the `scripts/check-*.sh` guards pass.
- Complete the clean-room and verification checklist in the pull request template.
- Update the relevant pages under `docs/` when you add a crate, CLI flag, output format, or decoded record type.

## Releasing

The version lives in exactly one place: `version` under `[workspace.package]` in the root `Cargo.toml`. Every crate
inherits it (`version.workspace = true`), and the binaries compile it in via `CARGO_PKG_VERSION` — which is what
`--version` prints and what PDF `/Producer` metadata carries. A git tag names a commit; it never supplies the version,
so a binary reports the same version whether it came from a GitHub Release, a checkout, or `cargo install`.

To cut a release:

1. Update `CHANGELOG.md`, bump `[workspace.package] version` in the root `Cargo.toml`, and run `cargo build` so
   `Cargo.lock` follows.
2. Refresh `THIRD-PARTY-NOTICES.md` if dependencies changed (`bash scripts/gen-third-party-notices.sh --check`).
3. Verify the tag against the manifest before pushing:

   ```sh
   bash scripts/check-release-version.sh v0.5.0
   ```

4. Commit, tag the commit `vx.y.z`, and push the tag. CI's `create-release` job runs all eight quality gates plus the
   version and notices checks before building and attesting cross-platform release archives.

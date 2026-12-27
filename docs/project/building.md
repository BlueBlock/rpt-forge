# Building

How to build, test and gate this workspace — and, where a choice looks arbitrary, why it is what it is.

## Toolchain

You need Rust **1.95** or newer. The floor is checked in CI by a job that builds on exactly that version, so it cannot
drift by accident.

The rule for moving it: **the MSRV rises when a dependency we want requires it, and for no other reason.**
1.95 is what `kdl` 6.6+ needs (and clears the previous floor of 1.92 required by `krilla` 0.8.2). State the reason
whenever it changes — a bare number with no rationale is how the previous floor (1.89) outlived the thing that set it,
holding back a PDF library nobody could name a reason to hold back.

## The basics

```sh
cargo build                # the whole workspace
cargo test                 # every test; DB-backed ones skip without RPT_DB_URL (see below)
cargo fmt --all            # format
cargo clippy --all-targets --all-features -- -D warnings
```

Two guard scripts encode invariants clippy cannot express, and CI runs both:

```sh
bash scripts/check-workspace-deps.sh    # every shared dep inherited via { workspace = true }
bash scripts/check-error-handling.sh    # discarded formula diagnostics; doubly-printed error causes
```

A third script, `scripts/check-release-version.sh v<x.y.z>`, guards a release rather than a change: it runs in CI only
on a version tag (see [CI](#ci)) and is worth running by hand before pushing one. It verifies that the tag matches
`[workspace.package] version`, every workspace member inherits `version.workspace = true`, and every publishable
internal path dependency in `[workspace.dependencies]` pins the same version.

To verify crates.io packaging across all 30 publishable workspace crates (excluding `rpt-test-support` and
`solstice-seed`, which set `publish = false`; `crates/metafile` publishes under the crates.io package name
`rpt-metafile` with `[lib] name = "metafile"`), run:

```sh
bash scripts/publish-crates.sh            # runs `cargo publish --workspace --dry-run`
bash scripts/publish-crates.sh --execute  # publishes to crates.io (requires CARGO_REGISTRY_TOKEN / `cargo login`)
```

`THIRD-PARTY-NOTICES.md` is generated, not hand-edited — regenerate it with `scripts/gen-third-party-notices.sh`
(needs `cargo install cargo-about --locked --features cli`) whenever a dependency is added, removed or bumped. It lists
every crate linked into the binaries, across all five release targets, plus the two bundled font licences, and both the
release archives and the Docker image ship it. `--check` fails if the committed file is stale; the release job runs
that before creating a release.

The dependency guard exists because a member crate re-declaring a `[workspace.dependencies]` crate with a bare version
silently compiles **two copies** that can drift apart — a failure that shows up as a baffling type mismatch, or worse,
as two font databases disagreeing.

## Docker

Pre-built multi-arch (`linux/amd64`, `linux/arm64`) `scratch` images are published automatically to GHCR on every release tag (`ghcr.io/blueblock/rpt-forge:<version>`, `:<major>.<minor>`, `:<major>`, and `:latest` for stable releases), carrying SLSA build provenance and SPDX SBOM attestations:

```sh
docker run --rm -v "$PWD:/data" ghcr.io/blueblock/rpt-forge:1 rpt inspect report.rpt
docker run --rm -v "$PWD:/data" ghcr.io/blueblock/rpt-forge:1 rpt-render report.rpt -o out.pdf
docker run --rm -i -v "$PWD:/data" ghcr.io/blueblock/rpt-forge:1 rpt-mcp

# Verify SLSA provenance on the published OCI image
gh attestation verify oci://ghcr.io/blueblock/rpt-forge:1 --repo BlueBlock/rpt-forge
```

Each image contains the **three** statically linked Linux binaries (`rpt`, `rpt-render` built with PostgreSQL, SQLite, and SQL Server `db-mssql` support, and `rpt-mcp`), a CA certificate bundle for PostgreSQL/SQL Server TLS verification, and, under `/usr/local/share/licenses/rpt-forge/`, the `LICENSE` and `THIRD-PARTY-NOTICES.md` the image redistributes on their behalf (there is no shell to read them with — extract them with `docker cp`).

To build the image locally from source (supports both `amd64` and `arm64` hosts via `TARGETARCH`):

```sh
docker build -t rpt-forge .
```

Mount the directory holding the report as `/data` and run any of them:

```sh
docker run --rm -v "$PWD:/data" rpt-forge rpt inspect report.rpt
docker run --rm -v "$PWD:/data" rpt-forge rpt-render report.rpt -o out.pdf
docker run --rm -i -v "$PWD:/data" rpt-forge rpt-mcp
```

The image has no system fonts, and it does not need any: a render uses the metric-compatible Liberation faces bundled in
`rpt-text` by default, so it produces the same output there as anywhere else. (Passing `--system-fonts` inside the image
finds nothing to scan and falls back to the same bundled faces.)

## Feature flags

There are few, deliberately, and none of them changes what a correct build *produces*:

| Crate                                         | Feature                                   | Effect                                                                                                                                           |
|-----------------------------------------------|-------------------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------|
| `rpt-reader`, `rpt-model`, `rpt-format-value` | `serde`                                   | Derive `Serialize`/`Deserialize` on the model and its value types.                                                                               |
| `rpt-text`                                    | `cosmic` (default)                        | The cosmic-text shaping stack (`CosmicLayout` + `FontProvider`). With it off, only the `FontDb` face resolver the PDF backend needs is compiled. |
| `rpt-render-cli`                              | `db-postgres`, `db-sqlite` (both default), `db-mssql` (opt-in) | Compile the live-DB backends. The `rpt-render` **library** never links a driver, so there is nothing to turn off there. SQL Server is opt-in because it pulls an async TDS client. `db-postgres` links rustls (with the `aws-lc-rs` provider, built from C) for TLS. |
| `rpt-formula`                                 | `differential`                            | Expose the tree-walking evaluator (the VM's differential-test reference) to external test crates.                                                |

`rpt-render` has **no** features, deliberately: every flag above changes *linkage*, and none changes *output*. A flag
that selected the text layout would change where a report paginates, so two builds of the same commit could disagree on
its page count — a build knob that moves the page breaks is not one worth having.

`ApproxLayout` is still useful — it reads no fonts at all, which is why the data-driven render baselines pass it
explicitly to `render_dataset_with`. It is chosen at the call site, never fallen into by omission.

## Targets

### WebAssembly (`wasm32-unknown-unknown`)

`wasm32-unknown-unknown` is a first-class target for the pipeline, and CI's `wasm` job builds **20 portable crates**
for it on every push: the reader/render/data path, its dependency-free leaves, the pure-Rust file/export crates, and the
JS bindings crate (`rpt-model`, `rpt-pages`, `rpt-layout`, `rpt-data`, `rpt-query`, `rpt-format-value`, `rpt-kdl`,
`rpt-formula`, `rpt-metafile`, `rpt-text`, `rpt-reader`, `rpt-render`, `rpt-render-pdf`, `rpt-render-svg`,
`rpt-render-csv`, `rpt-render-xlsx`, `rpt-render-util`, `rpt-db-xml`, `rpt-db-json`, `rpt-wasm`).

Native-only crates are excluded **by design** rather than by defect — the live database drivers (`rpt-db-postgres`,
`rpt-db-sqlite`, `rpt-db-mssql`, `rpt-db-odbc`) and Windows-native crates (`rpt-render-winprint`,
`rpt-text-directwrite`, `rpt-viewer`). Platform and database clients live behind traits (`RowSource`, `TextLayout`,
`PageBackend`) precisely so the portable core never links them.

Font handling needs no filesystem: the Liberation faces are compiled in with `include_bytes!`, and the bundled set is
the default source. A WASM host gets real shaping and real metrics, not an approximation.

To build the Node.js and Web ESM JS/TS bundles under `packages/rpt-forge-wasm/dist/` and run the Node.js end-to-end
test suite locally (also gated in CI's `wasm` job):

```sh
bash scripts/build-wasm.sh
node packages/rpt-forge-wasm/test.mjs
```

### Windows-native crates

Four workspace members target native Windows APIs: `rpt-viewer` (Win32 GDI GUI), `rpt-render-winprint` (Win32 printing
and offscreen HDC rendering), `rpt-db-odbc` (ODBC 3.8 driver manager), and `rpt-text-directwrite` (DirectWrite text
shaping). All four target-gate their `windows`/`odbc-api` dependencies so `cargo check` / `cargo clippy` / `cargo test`
across the workspace stay clean on Linux and macOS, while Windows CI runs the full native tests (including Win32 GUI
automation tests for `rpt-viewer`).

## Fonts, and why a render can differ between machines

By default a render uses the **bundled** Liberation/DejaVu faces, so the same report produces the same geometry
everywhere. `rpt-render --system-fonts` opts into the host's installed library instead, which is what you want when the
host has the report's real fonts — and which makes the output a property of that machine.

When something looks wrong, start here:

```sh
rpt-render --list-fonts              # count, source, generic mappings, searched directories
rpt-render --list-fonts -v           # every face with its path
rpt-render --list-fonts --system-fonts -v
```

That prints the directories it searched **whether or not they exist**, which is usually the answer: a font that is
absent because its directory was never there looks identical, in a render, to a font that failed to load.

## Tests, and the four layers

The pipeline is tested at four boundaries so a failure names the stage that broke rather than requiring a bisection:

| Layer   | Harness                                        | Isolates                                                             |
|---------|------------------------------------------------|----------------------------------------------------------------------|
| **L1**  | `apps/rpt-cli/tests/json_baseline.rs`          | the decoder — the full serde dump of the decoded model               |
| **L2**  | `crates/rpt-render/tests/dataset_baselines.rs` | `rpt-data`: selection, sort, grouping, summaries, formula evaluation |
| **L3**  | `crates/rpt-render/tests/postgres_fixtures.rs` | layout and pagination — the Page IR                                  |
| **L4a** | `crates/rpt-render/tests/pdf_baselines.rs`     | the PDF writer's serialization, as an operator listing               |
| **L4b** | `crates/rpt-render/tests/pdf_artifacts.rs`     | the finished artifact: structure, `/Widths`, does a reader parse it  |

`crates/rpt-render/tests/typography_baselines.rs` is a sixth harness at L3, over the data-free typography fixtures.

Every layer but L4b compares against a committed baseline and blesses with `RPT_BLESS=1`; L4b asserts relationships
within the artifact instead, so it has nothing to bless:

```sh
RPT_BLESS=1 cargo test -p rpt-cli --test json_baseline
RPT_BLESS=1 cargo test -p rpt-render --test pdf_baselines
```

**Read the diff before blessing.** A one-line change that moves forty unrelated values is the harness telling you the
change was broader than you thought.

Only `postgres_fixtures` needs a database. Every other harness — including the L3 typography one, whose fixtures bind no
datasource — is hermetic and runs in the plain `cargo test` job.

This table is the layer map; what each corpus *contains* — the Solstice universe, the legacy fixtures, and
what every fixture at each layer buys — is [Testing the renderer](../rendering/09-testing-parity.md).

## The database-backed corpus

```sh
docker compose up -d --wait
export RPT_DB_URL=postgres://rpt:rpt@localhost:55432/rptfixtures
cargo test -p rpt-render --test postgres_fixtures
```

**`postgres_fixtures` skips silently when `RPT_DB_URL` is unset.** A DB-less `cargo test` therefore reports green while
verifying nothing at that layer. Every harness asserts a non-zero fixture count in both check and bless mode to stop
that being mistaken for coverage — but if you are relying on L3 having run, check that it did.

## CI

Ten jobs in `ci.yml`. Eight gate a release: `check` (guards, `rustfmt`, `clippy`, build, and `RUSTDOCFLAGS=-D warnings cargo doc --workspace --lib --no-deps --all-features`), `test`, `msrv`, `feature-matrix`, `baseline`, `cargo-deny` (`advisories`, `bans`, `licenses`, `sources`), `render-fixtures`, and `wasm` all have to pass before `create-release` runs on a version tag.

Three companion security workflows run alongside `ci.yml`:

- **`fuzz.yml`** — runs the `cargo-fuzz` libFuzzer targets under [`fuzz/`](../../fuzz/README.md) (`fuzz_rpt_reader`, `fuzz_formula`, `fuzz_metafile`) against untrusted binary and formula inputs.
- **`zizmor.yml`** — static security analysis of all GitHub Actions workflow files.
- **`scorecard.yml`** — OpenSSF Scorecard supply-chain security checks.

`create-release` first checks that the tag matches the version the binaries carry (`scripts/check-release-version.sh`,
runnable locally with the tag you are about to push). The version has one source —
`[workspace.package] version` in the root `Cargo.toml`, inherited by every crate and compiled in as
`CARGO_PKG_VERSION` — so the tag is verified against the manifest rather than injected into the build, and a mistyped
tag fails before the release exists instead of shipping binaries whose `--version` names something else. It then
checks that `THIRD-PARTY-NOTICES.md` still matches the lock file (since every archive ships a copy of it) and uploads a
workspace **SPDX SBOM** (`rpt-forge-vX.Y.Z.spdx.json`) derived from `Cargo.lock`.

`render-fixtures` gating is deliberate despite needing a service container — it already runs on every push, so it costs
no extra CI time, and for a release whose claim is that the render pipeline is trustworthy it is the most consequential
of the three that were once ungated.

A tagged release also emits **SLSA build provenance** and a signed **SPDX SBOM attestation** for every archive it
uploads. The checksum beside an archive is computed by the same job that produced it, so it attests to nothing an
attacker inside that job could not forge; the attestations are signed with an OIDC identity tied to this workflow and
commit, so a consumer can verify *where* a binary was built and its dependency inventory:

```sh
gh attestation verify rpt-forge-vX.Y.Z-<target>.tar.gz --repo BlueBlock/rpt-forge
gh attestation verify rpt-forge-vX.Y.Z-<target>.tar.gz --repo BlueBlock/rpt-forge --predicate-type https://spdx.dev/Document
```

A tagged release builds the binaries (`rpt`, `rpt-render`, and `rpt-mcp` on all five targets, plus `rpt-viewer.exe` on
`x86_64-pc-windows-msvc`), splits their debug symbols into a sidecar, and uploads the symbols as a **separate
asset** — so the ordinary download is small and symbols are fetched only to decode a trace. Drop the sidecar next to the
binary and backtraces resolve names and source lines again; delete it and the binary still runs, still reporting the
panic message and where it was raised (that much comes from `#[track_caller]` data compiled in, not from debug info). To
symbolicate an archived trace offline:

```sh
addr2line -e rpt-render.debug -f -C <addr>
```

Every action is pinned by commit SHA with its version in a trailing comment. Note that
`dtolnay/rust-toolchain` derives its Rust version from the ref it is invoked with, so pinning it to a SHA removes that
signal — every call site states `toolchain:` explicitly, and the `msrv` job is what proves the wiring, since a dropped
input would otherwise just build on the runner's default.

---

← [The codebase](codebase.md) · **Back to the** [project index](README.md)

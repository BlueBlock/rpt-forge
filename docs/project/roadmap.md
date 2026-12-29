# Roadmap

## Laser-Focused Mission

**`rpt-forge` is a vendor-independent, high-fidelity Crystal Reports (`.rpt`) runtime and migration/preservation bridge.**

The project exists to do **two tightly coupled jobs — and nothing else**:

1. **High-Fidelity `.rpt` Runtime & Verification Oracle (Day-1 Escape & Preservation):**
   Execute and render existing `.rpt` files faithfully across Linux, macOS, Windows, containers, and WebAssembly with
   zero SAP runtime or Windows dependency — so organizations can run legacy portfolios immediately, preserve archival
   `.rpt` assets indefinitely, and generate deterministic ground-truth outputs (data rows + PDF/PNG pages) to verify
   migrations.
2. **High-Fidelity Open-Format Conversion & Migration Off-Ramp (`.rpt` → Open Spec → Modern Stack):**
   Decode proprietary binary `.rpt` files losslessly into an open, human- and AI-readable representation
   (`.rpt.kdl` + sidecar assets, exhaustive JSON, extracted SQL, parsed formulas, and `rpt-mcp` tools) so teams and AI
   assistants can inspect, lightly adjust during transition, and migrate cleanly *away* from `.rpt` into mainstream
   target stacks (HTML/CSS→PDF, Typst, QuestPDF, BI, SQL/code).

```text
Day-1 runtime & oracle: .rpt     ──(rpt-reader)────▶ rpt-model ──▶ PDF / CSV / XLSX / SVG / HTML
Open-format bridge:     .rpt     ──(rpt kdl / json)▶ .rpt.kdl / JSON / SQL / MCP ──▶ AI / team migration to modern stack
Transition edits:       .rpt.kdl ──(rpt-kdl parse)─▶ rpt-model ──▶ verified render equivalence against original .rpt
```

**Target Outcome:** A focused, rock-solid open-source legacy `.rpt` runtime and migration toolkit — now GA at
**v1.4.0** and in steady-state maintenance, with issue-driven backlog items tracked below.

---

## Decision Gate (Scope Filter)

Before starting any new crate, CLI command, format change, or UI feature, evaluate it against this binary filter:

> **Does this directly improve (A) high-fidelity `.rpt` runtime parity & verification-oracle accuracy, or (B) high-fidelity `.rpt` extraction & migration off `.rpt` into modern stacks?**

If the answer is **no**, do not build it.

### Explicit Non-Goals (Cut or Frozen)

- **Cut — Visual Band Designer:** Never build a GUI report designer. Teams should not author new reports in Crystal's
  paradigm, and building a designer is a multi-year distraction from runtime parity and migration quality.
- **Cut — Destination Authoring Ecosystem (`.rptx` bundles & v2 format extensions):** `.rpt.kdl` is strictly an open,
  lossless interchange, inspection, and transition format mirroring `.rpt` semantics — **not** a competing long-term
  reporting format. Once a team migrates off `.rpt`, they should land in mainstream technology they already own.
- **Kept Current (Engine Parity) — `rpt-viewer` & `rpt-render-winprint`:** Keep `rpt-viewer` aligned with core
  `rpt-render` capabilities (e.g., `.rpt.kdl` loading, `--font-dir`, layout/export parity) and keep
  `rpt-render-winprint` compiling cleanly; avoid unrelated Win32 UI polish or visual designer sprawl. Keep primary
  feature investment focused on the headless cross-platform library/CLI/container and `rpt-mcp` surfaces.
- **Out of Scope — General Binary `.rpt` Semantic Writer:** Keep byte-level write hygiene (`rpt anonymize`,
  `rpt reencode`, `rpt patch`); do not invest in general `rpt-model` → binary `.rpt` TSLV lowering.

---

## Shipped Foundation (v1.0 GA)

The core runtime, open-format bridge, and corpus infrastructure are shipped and verified in `v1.0.0`–`v1.0.2`:

- **Runtime & verification oracle:** Full binary `.rpt` decode across main and subreport streams; Crystal & Basic
  formula engine with 3-pass evaluation and `UflRegistry`; PostgreSQL, SQLite, MSSQL (`db-mssql`), Windows ODBC,
  XML/XSD, and host-pushed JSON/CSV data sources (including `QESession` stored-procedure routing and `postgres`,
  `mssql`, `db2`, `oracle`, `sqlite`, `mysql`, `odbc` SQL dialects); tagged PDF, checked PDF/A & PDF/UA-1, SVG, HTML,
  CSV/TSV/JSON, XLSX, and Win32 print backends; multi-level `N×M` cross-tabs, 16 chart families (including group-scoped
  Gantt, 3D, scatter/bubble, OHLC, radar/gauge), geographic `MapObject` choropleths, UAX #9 RTL BiDi PDF shaping,
  `--font-dir`, and sandboxed `--image-dir` dynamic pictures.
- **Lossless `.rpt.kdl` & AI migration bridge:** Bidirectional [`crates/rpt-kdl`](../../crates/rpt-kdl) proven to exact
  Page-IR equality across the committed corpus, direct `.rpt.kdl` loading across `rpt-render`, `rpt-viewer`, and
  `rpt-mcp`, verified `rpt migrate`, and single-call recursive `get_migration_brief` in `apps/rpt-mcp`.
- **Corpus, releases & playbooks:** Consolidated 33-report [Solstice corpus](solstice-corpus-requirements.md) + base
  template blessed across L1/L3 baselines (legacy Meridian retired), signed SLSA/SBOM static release archives, signed
  multi-arch `scratch` Docker image on GHCR, and workflow guides for
  [running headless](../guides/headless-runtime.md) and [migrating off `.rpt`](../guides/migrating-off-rpt.md).

---

## Post-1.0 Roadmap

### Immediate — `v1.0.x` Hygiene & Hardening *(Shipped)*

Low-risk polish and invariant tightening completed before adding new CLI/MCP surface:

- **Documentation drift sync *(Shipped)*:** Aligned [support matrix](../reader/02-support-matrix.md) (maps rendered),
  [`rpt` CLI docs](../reader/03-cli.md) (`rpt migrate`, all 7 SQL dialects),
  [`rpt-render` CLI docs](../rendering/08-cli.md) and `apps/rpt-render-cli/src/main.rs` module doc (`--json`,
  `--csv`, `--font-dir`, `--image-dir`, `.rpt.kdl` input), [migration guide](../guides/migrating-off-rpt.md)
  (`render_report` format list and oracle reference), [building guide](building.md) (18 WASM-gated crates), and
  [Solstice requirements](solstice-corpus-requirements.md) (33 reports + native 2-level nested R16 Cross-Tab).
- **CI WASM compile-gate expansion *(Shipped)*:** Added `rpt-render-svg`, `rpt-render-csv`, `rpt-render-xlsx`,
  `rpt-db-xml`, and `rpt-db-json` to the `wasm` job in `.github/workflows/ci.yml` (18 portable crates gated on every PR).
- **Sidecar asset collision safety (`rpt-kdl` / `rpt migrate` / `rpt kdl` / `rpt-mcp`) *(Shipped)*:** Added
  `assets-dir="…"` root-node support, relative-path traversal validation, and report-scoped `<stem>.assets/` sidecar
  subdirectories across `rpt migrate`, `rpt kdl <out>`, and `rpt-mcp` `export_report`, while keeping legacy unprefixed
  `.rpt.kdl` files 100% backward-compatible.

### `v1.1.0` — Unified Oracle, MSSQL Out-of-the-Box & Estate Triage *(Shipped)*

High-ROI additions that close the remaining gaps in both Day-1 enterprise runtime execution and estate-scale migration:

- **Multi-format `rpt-render --format` *(Shipped on `main`)*:** Exposed `pdf` (default), `svg` (`--page <N>` or
  directory), `html`, `csv`, `tsv`, `json-rows`, and `xlsx` (`--data-only`) — with automatic `-o` extension inference —
  directly from `rpt-render` CLI and the `scratch` Docker image, unifying visual and data-row oracle generation.
- **Fixture data inputs in `rpt-mcp` `render_report` *(Shipped on `main`)*:** Added `jsonPath`/`jsonData`/`jsonTable`,
  `csvPath`/`csvData`/`csvDelimiter`, and `xmlPath`/`xmlTable`/`xsdPath` support alongside saved data so AI migration
  workflows can run closed-loop visual and data-row oracles on data-less `.rpt` and `.rpt.kdl` files.
- **SQL Server (`db-mssql`) in Release & Docker builds *(Shipped on `main`)*:** Enabled pure-Rust `tiberius` + `rustls`
  `db-mssql` support (+1.03 MB measured binary delta, zero new `cargo-deny` or notice issues) in prebuilt GitHub Release
  archives (`.github/workflows/ci.yml`) and `Dockerfile` / `ghcr.io/blueblock/rpt-forge` so SQL Server estates work out
  of the box.
- **Enriched `get_migration_brief` (`rpt-mcp`) *(Shipped on `main`)*:** Added `PictureObject.location_formula`
  inventory, full conditional-formatting and custom-function bodies, `MapObject` inventory, and an explicit
  `migrationRisks` section (non-pushed `record_selection` clauses, formula errors, detected unknown/UFL function calls,
  `WhilePrinting`/`Shared` pass-timing dependencies, pagination/underlay flags, dynamic image formulas, and
  unsupported/rare object kinds).
- **Estate-scale audit & batch migration (`rpt audit` / batch `rpt migrate`) *(Shipped on `main`)*:** Added recursive
  directory scanner (`rpt audit <dir|file> [--json|--csv]`) outputting a migration-readiness matrix across `.rpt` and
  `.rpt.kdl` estates, paired with collision-safe recursive batch migration (`rpt migrate <dir> -o <out-dir>`).
- **Semantic diff & oracle comparison (`rpt diff`) *(Shipped on `main`)*:** Added structural diff of two `.rpt` /
  `.rpt.kdl` definitions (`rpt diff <a> <b>`, covering SQL, tables/links, parameters, formulas, grouping/summaries,
  layout, and subreports) plus `--oracle` CSV/TSV/JSON data-row parity checking with numeric tolerance (`--tolerance`).

### `v1.2.0` — Production Batch Ergonomics, SP40 Parity & Custom Functions *(Shipped)*

High-ROI runtime depth, batch throughput, and Crystal SP40 parity additions:

- **Subreport saved data *(Shipped)*:** Decodes `Subdocument N/SavedRecordsStream` batches and renders offline
  saved-data subreports end-to-end under `--saved` (verified on `Top5USAsubCanada.rpt` and sibling fixtures).
- **Basic-syntax Report Custom Functions *(Shipped)*:** Classifies and compiles named Basic-syntax
  `Function <Name> (...) [As <Type>]` declarations alongside Crystal-syntax `Function (...)` across `rpt-reader`,
  `rpt-formula`, `rpt formulas`, `rpt audit`, and `rpt-mcp`.
- **Font family aliases (`--font-map`) *(Shipped)*:** Repeatable case-insensitive `--font-map Legacy=Substitute`
  applied consistently across layout metrics (`rpt-text`), PDF embedding (`rpt-render-pdf`), and emitted SVG/HTML/XLSX
  font families.
- **Page slicing (`--pages`) & per-group bursting (`--burst-group1`) *(Shipped)*:** `--pages <range>` (e.g. `1-5`,
  `1,3,7-`) across all output formats and `--burst-group1 -o <dir>` splitting grouped reports into per-Group-1 files
  (`001-<slug>.<ext>`).
- **Persistent JSON-lines batch worker mode (`rpt-render --worker`) *(Shipped)*:** Reuses a single pre-loaded
  `CosmicLayout` and decoded report template cache across stdin JSON-lines jobs (including inline `jsonData` payloads)
  so .NET, Java, Node, and Python hosts avoid per-report process startup and font-load overhead (`2.59×` speedup).
- **CLI/Docker UFL ergonomics (`--ufl-pack common`) *(Shipped)*:** Distinguished unregistered UFL calls from syntax
  errors in data-pipeline, `EvalSchedule`, and layout diagnostics, and shipped opt-in `--ufl-pack common`
  (`SpellNumber`, `BarcodeC39`/`UflCode39`, `BarcodeC128`/`UflCode128`, `UflFormatPhone`, `UflSlugify`).
- **Large-tier performance profiling *(Shipped)*:** Profiled Solstice `R07` (`1,000,951` rows fetched / `121,394`
  selected → `348` pages, `11.3 s`, `4.40 MB` PDF, `4.50 GB` peak RSS) and `--worker` batch throughput (`8.5 ms/PDF`
  warm, `2.59×` speedup) in [benchmarks.md](benchmarks.md).
- **Solstice Delivery 008 SP40 parity *(Shipped)*:** Per-Cross-Tab measure isolation, `Suppress Label` header collapse,
  unformatted total cell preservation, left-flush horizontal continuation strips, 2-D subdivided Cross-Tab charts, and
  native SP40 `Graphic_Location` dynamic pictures across 36 blessed Solstice reports (75 L3 baselines).

### `v1.3.0` — WebAssembly / JS Package, Report Alert Builtins & crates.io Publishing *(Shipped)*

- **Thin WASM/JS package (`crates/rpt-wasm` + `packages/rpt-forge-wasm/`) *(Shipped)*:** Offline `wasm-bindgen`
  bindings and dual Node.js/Web ESM bundles (`scripts/build-wasm.sh`, gated in CI's expanded 20-crate `wasm` job with
  live Node.js E2E tests) exposing `inspectRpt`, `inspectKdl`, `rptToKdl`, `rptToJson`, `kdlToJson`, `renderRpt`, and
  `renderKdl` across PDF, SVG, HTML, CSV, TSV, JSON-rows, and XLSX.
- **Report Alert formula builtins & structured alert output *(Shipped)*:** Implemented Crystal's
  `IsAlertEnabled(name)`, `IsAlertTriggered(name)`, and `AlertMessage(name)` formula builtins (classified as
  `WhilePrintingRecords` and wired live through `AlertScope` / `AlertTracker`), and surfaced triggered `alerts` in
  `rpt-render --worker`, `rpt-mcp` `render_report`, and `rpt-wasm`.
- **crates.io publishing (`scripts/publish-crates.sh`) *(Shipped)*:** Initiated topological workspace publishing for the
  30 publishable `rpt-*` crates at `v1.3.0`.

### `v1.4.0` — Large-Dataset Memory & SQL Pushdown Optimization *(Shipped)*

- **Schema-shared `Row` storage & zero-clone cell ingestion *(Shipped)*:** Added `rpt_data::RowSchema` and
  `Row::from_schema` across live DB drivers, `SavedDataSource`, CSV, JSON, and XML row sources, cutting unpushed 1M-row
  peak RSS by `3.45×` (`4,500.3 MB` → `1,303.2 MB`) with zero breaking API changes.
- **Expanded SQL `WHERE` pushdown *(Shipped)*:** Pushed constant `Date`/`DateSerial`/`CDate`, `DateTime`/`CDateTime`,
  and `Time`/`TimeSerial`/`CTime` constructors, bound multi-value/range `{?Param}` `IN` lists, and sargable
  `Year({date_or_datetime_field}) <cmp> <year>` bounds across all 7 dialects, dropping 1M-row Solstice `R07` to
  **`255.6 MB` peak RSS** (`17.6×` reduction) and **`3.96 s`** wall-clock (`3.5×` faster) in
  [benchmarks.md](benchmarks.md).

### Backlog — Issue-Driven (On-Demand)

Concrete remaining gaps tracked across the documentation; none are scheduled unless driven by real-world reports or user issues:

- **Conditional pagination formulas ([04-pagination.md](../rendering/04-pagination.md)):** Section condition formulas
  for `NewPageBefore`, `NewPageAfter`, `KeepTogether`, `ResetPageNumberAfter`, and `PrintAtBottomOfPage` are already
  decoded into `rpt-model`, and section visibility/color formulas already evaluate — only wiring the pagination subset
  into the layout pass remains.
- **Live `mysql://` / `mariadb://` database driver ([08-cli.md](../rendering/08-cli.md)):** `rpt-query` already
  generates `mysql` dialect SQL and `rpt-render` recognizes the URL schemes; live `--db` execution is not wired yet
  (current alternatives: host-pushed `--json`/`--csv` or Windows ODBC).
- **`0x0150` Report Alert static metadata ([02-support-matrix.md](../reader/02-support-matrix.md)):** Alert condition
  (`_ac`) and message (`_mf`) formulas (`0x0076`), the `IsAlertEnabled`/`IsAlertTriggered`/`AlertMessage` builtins, and
  structured `alerts` output are shipped; decoding `0x0150` static message text and the enabled/disabled toggle waits on
  a clean-room Crystal Designer probe fixture.
- **Minor deferred coverage:** Map trailing flags (`0x011b` / `0x012a` in
  [06-block-catalog.md](../format/06-block-catalog.md), pending additional map samples) and minor deferred builtins
  (`Rnd`, `Timer`, `Roman(n, 1..4)` in [03-builtins.md](../formula-engine/03-builtins.md)).

### Deferred / Won't Do (Revisit Only on User Demand + Fixture)

- **Flash / Xcelsius:** *Why:* Adobe Flash reached EOL in 2020 and SAP retired Xcelsius/Dashboards. *Alternative:*
  recognized at family level and surfaced in `rpt audit` / `rpt-mcp`. *Revisit trigger:* a real user issue with a
  sanitized `.rpt` fixture requiring static metadata extraction.
- **OLAP Grids:** *Why:* High-complexity MDX/cube subsystem (~12 `0x00d0`–`0x0164` record tags plus a dedicated OLAP
  connector) serving a tiny, largely retired subset of estates. *Alternative:* native `N×M` Cross-Tabs (`0x00a1`) are
  fully supported, and OLAP records are recognized and flagged by `rpt audit` / `rpt-mcp`. *Revisit trigger:* concrete
  external demand accompanied by a real `.rpt` fixture.
- **XML/XSLT export definitions:** *Why:* Niche legacy Crystal export-transform definitions with low migration ROI.
  *Alternative:* `rpt-render --format json-rows|csv|tsv|xlsx` and `.rpt.kdl` cover modern data extraction and migration.
  *Revisit trigger:* a user issue with a real `.rpt` fixture requiring export-definition extraction.

---

## Architectural Guardrails

1. **Preserve the stored-vs-derived boundary:** `rpt-model` and `rpt-json` remain faithful to stored `.rpt` facts so L1
   decode regression baselines never drift. Derived migration summaries or analytics live strictly in consumers (`rpt`,
   `rpt-mcp`, `rpt-query`), never as stored fields on `rpt-model`.
2. **Keep the core WASM-safe and safe Rust:** `rpt-model`, `rpt-kdl`, `rpt-formula`, `rpt-layout`, and core renderers
   stay pure Rust with `unsafe_code = "forbid"` so CLI, server, container, and WebAssembly callers share one engine.
3. **Keep binary `.rpt` writing minimal:** Byte-level write hygiene (`anonymize`, `reencode`, `patch`) stays supported;
   full semantic binary `.rpt` authoring remains out of scope.

---

← [Solstice corpus requirements](solstice-corpus-requirements.md) · [The project](README.md) →

# Changelog

All notable changes to **rpt-forge** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.4.0] - 2026-12-28

Performance and SQL pushdown release introducing schema-shared `Row` storage (`RowSchema` / `Row::from_schema`),
zero-clone owned cell ingestion, and expanded SQL `WHERE` pushdown across all 7 dialects — reducing 1M-row Solstice
`R07` peak RSS by `17.6×` (`4,500.3 MB` → `255.6 MB`) and cold wall-clock time by `3.5×` (`13.84 s` → `3.96 s`), plus
supply-chain stewardship documentation (`SECURITY.md`).

### Performance
- **Schema-shared `Row` storage & zero-clone cell ingestion (`rpt-data`, `rpt-db-json`, `rpt-db-xml`):** Added
  `RowSchema` and `Row::from_schema` so bulk row sources (`rows_from_cells_reporting`, `SavedDataSource`, CSV, JSON,
  XML, and all live DB drivers) store one flat `Arc<[Value]>` per row sharing a single `Arc<RowSchema>` lookup table
  instead of per-row `BTreeMap`s with duplicated full/short keys and cloned values. Cuts unpushed 1M-row `R07` peak
  RSS by `3.45×` (`4,500.3 MB` → `1,303.2 MB`) and query fetch time by `1.82×` (`6.64 s` → `3.65 s`) with zero breaking
  API changes.
- **Expanded SQL `WHERE` pushdown (`rpt-query`):** Extended `push_down_selection_for` across all 7 dialects to push
  constant `Date`/`DateSerial`/`CDate`, `DateTime`/`CDateTime`, and `Time`/`TimeSerial`/`CTime` constructors, bound
  multi-value/range `{?Param}` `IN` lists, and sargable `Year({date_or_datetime_field}) <cmp> <year>` bounds. Combined
  with `RowSchema`, Solstice `R07` `large` tier drops from `4,500.3 MB` → **`255.6 MB`** peak RSS (`17.6×` less RAM)
  and `13.84 s` → **`3.96 s`** wall-clock (`3.5×` faster).

### Documentation & Maintenance
- **Ownership & Supply-Chain Stewardship (`SECURITY.md`, `README.md`, crate READMEs):** Documented stewardship,
  signed provenance, and immutable container digest guidance.
- **CI & Dependencies:** Updated `rand_chacha` and GitHub Actions workflow pins, and hardened `dependabot-automerge`
  with transient base-branch retry logic.

## [1.3.0] - 2026-12-26

Feature release adding thin WebAssembly / JavaScript bindings (`crates/rpt-wasm` + `packages/rpt-forge-wasm/`) with
dual Node.js and Web ESM bundles gated by live Node.js E2E tests in CI, Crystal Report Alert formula builtins
(`IsAlertEnabled`, `IsAlertTriggered`, `AlertMessage`), structured alert reporting across `rpt-render --worker`,
`rpt-mcp`, and `rpt-wasm`, and crates.io workspace publishing.

### Added
- **WebAssembly / JavaScript bindings (`crates/rpt-wasm` + `packages/rpt-forge-wasm/`):** Added a thin `wasm-bindgen`
  crate (`inspectRpt`, `inspectKdl`, `rptToKdl`, `rptToJson`, `kdlToJson`, `renderRpt`, `renderKdl`) with
  `scripts/build-wasm.sh` generating dual Node.js and Web ESM + TypeScript `.d.ts` bundles, verified end-to-end in
  Node.js and gated in CI's expanded 20-crate `wasm` job.
- **Report Alert formula builtins & structured alert output (`rpt-formula`, `rpt-data`, `rpt-layout`, `rpt-render`, `rpt-mcp`):**
  Implemented `IsAlertEnabled(name)`, `IsAlertTriggered(name)`, and `AlertMessage(name)` via `EvalContext::alert_info`
  and `AlertScope`, classified alert queries as `WhilePrintingRecords` in `classify_eval_time`, and exposed triggered
  `alerts` in `rpt-render --worker`, `rpt-mcp` `render_report`, and `rpt-wasm` metadata JSON.

## [1.2.0] - 2026-12-26

Feature and parity release adding production batch and container ergonomics (`--worker` JSON-lines batch mode,
`--font-map`, `--pages`, `--burst-group1`, `--ufl-pack common`), Basic-syntax Report Custom Functions, end-to-end
subreport saved-data rendering, release performance profiling (`docs/project/benchmarks.md`), and Solstice Delivery 008
Crystal SP40 Cross-Tab, chart, and dynamic-picture parity fixes.

### Added
- **Font family aliases (`--font-map`):** Added repeatable case-insensitive `--font-map <Legacy=Substitute>` on
  `rpt-render` (backed by `FontDb::with_aliases`, `FontProvider::with_aliases`, `RenderOptions::font_map`,
  `PdfOptions::font_map`, and `PagedDocument::remap_fonts`) so legacy Windows faces like `Calibri` or `Tahoma` map
  consistently across layout metrics, PDF embedding, and SVG/HTML/XLSX output.
- **Page range slicing (`--pages <range>`):** Added `PagedDocument::slice_pages` (remapping checkpoints and PDF outline
  destinations) and `--pages <range>` (e.g. `1-5`, `1,3,7-`, `-4`) on `rpt-render` across PDF, SVG, HTML, CSV, TSV,
  JSON-rows, and XLSX output.
- **Per-Group-1 bursting (`--burst-group1`):** Added `--burst-group1 -o <dir>` on `rpt-render` to split grouped reports
  into deterministic per-Group-1 output files (`001-<slug>.<ext>`, `002-<slug>.<ext>`, …) with per-group pagination and
  grand totals.
- **Persistent JSON-lines batch worker (`rpt-render --worker`):** Added a long-lived worker mode that loads
  `CosmicLayout` once, caches decoded `.rpt`/`.rpt.kdl` templates by `(path, mtime, size)`, accepts one JSON request
  per stdin line (including inline `jsonData` payloads), and emits one JSON status line per job on stdout (`2.59×`
  faster than per-report process spawns in release benchmarks).
- **CLI/Docker UFL ergonomics (`--ufl-pack common` & diagnostics):** Expanded `UflRegistry::with_common_ufls()` with
  `SpellNumber`/`UflSpellNumber`, `UflCode128`/`BarcodeC128`, and `BarcodeC39`, wired `UflRegistry` through
  `FormulaRegistry`, `DatasetOptions`, `RenderOptions`, and `rpt-render --ufl-pack common`, and surfaced clear
  `unregistered UFL or unknown function` diagnostics across data-pipeline, `EvalSchedule` read-pass, and layout
  evaluation.
- **Large-tier performance profiling (`docs/project/benchmarks.md`):** Profiled and documented Solstice `R07` at
  `small` (`10k` rows) and `large` (`1M` rows → 348 pages in `11.3 s`, `4.40 MB` PDF) alongside `--worker` throughput.
- **Basic-syntax Report Custom Functions (`rpt-reader`, `rpt-formula`, `rpt`):** Extended `is_custom_function_body` and
  `parse_custom_function` to recognize named Basic-syntax `Function <Name> (...) [As <Type>]` declarations (closing the
  Delivery 008 Basic-syntax finding), and updated `rpt formulas` to register and validate Report Custom Functions.

### Bug Fixes
- **Per-Cross-Tab summary isolation (`rpt-layout`):** Parsed each Cross-Tab's own measures from its decomposed
  data-cell `Summary` template fields (`CrossTabTemplate::measures`) instead of attributing report-wide
  `crosstab_measures(report)`, preventing unrelated group summaries or sibling Cross-Tab measures from leaking into
  every Cross-Tab cell and restoring exact `CurrentFieldValue` evaluation and per-measure formatting on multi-Cross-Tab
  reports (`35_multilevel_crosstab_and_chart`, `36_dynamic_picture_and_crosstab_cond`,
  `37_custom_functions_and_wide_crosstab`).
- **Cross-Tab `Suppress Label` collapse & unformatted total cells (`rpt-layout`):** Collapsed row/column header tracks
  whose `CrossTabDimension::suppress_label` is `true` completely out of the rendered grid (matching Crystal SP40 on
  `35_multilevel_crosstab_and_chart`), and preserved explicitly authored empty conditional-formatting templates on Row
  Total / Column Total / Grand Total cells instead of inheriting data-cell `Back_Color` fills (matching Crystal SP40 on
  `36_dynamic_picture_and_crosstab_cond`).
- **Cross-Tab horizontal continuation strips (`rpt-layout`):** Anchored horizontal overflow strips (`si >= 1`) flush at
  the printable left margin (`x = 0`, width `content_w`), matching Crystal SP40's 5-column continuation pagination
  (`12/12` pages on `37_custom_functions_and_wide_crosstab`).
- **Subdivided Cross-Tab charts (`rpt-layout`):** Added adjacent-section binding priority (`find_crosstab_for_chart`)
  and 2-D `"<category> & <series>"` multi-series aggregation (`crosstab_chart_series_multi`) so `ChartLayoutType::CrossTab`
  bar/line charts render per-series grouped bars and legends (matching Crystal SP40 on `35_multilevel_crosstab_and_chart`).
- **Native SP40 `Graphic_Location` dynamic pictures & custom-function auditing (`rpt-layout`, `rpt`, `rpt-mcp`):**
  Resolved `format.condition_formulas["Graphic_Location"]` alongside `PictureObject.location_formula` in dynamic image
  rendering (`--image-dir`), `rpt audit`, and `rpt-mcp` `get_migration_brief`, and parsed `0x0076` Report Custom
  Functions with `rpt_formula::parse_custom_function` in `rpt audit` and `rpt-mcp` `get_migration_brief` (eliminating
  false-positive `Function` UFL diagnostics on `37_custom_functions_and_wide_crosstab`).

### Corpus
- **Solstice corpus (Delivery 008):** Ingested 3 new Crystal SP40 probes (`35_multilevel_crosstab_and_chart`,
  `36_dynamic_picture_and_crosstab_cond`, `37_custom_functions_and_wide_crosstab`), expanding the blessed Solstice
  corpus to 36 reports and 75 L3 PostgreSQL Page IR baselines.

## [1.1.0] - 2026-12-26

Feature release delivering a unified multi-format CLI oracle, fixture-driven MCP rendering for data-less reports,
out-of-the-box SQL Server (`db-mssql`) support in prebuilt archives and GHCR Docker images, estate-scale migration
triage (`rpt audit`, batch `rpt migrate`, `rpt diff`), collision-safe `.rpt.kdl` sidecar assets, and an expanded
18-crate WebAssembly CI gate.

### Rendering, Oracle & Database Runtime
- **Multi-format `rpt-render --format`:** Added `-f` / `--format` (`pdf` default, `svg`, `html`, `csv`, `tsv`,
  `json-rows`, `xlsx`), `--page <N>` (single-page SVG; directory `-o` for multi-page `page-001.svg`..`page-NNN.svg`),
  `--data-only` (raw unstyled XLSX cells), and automatic `-o` extension inference (`.pdf`, `.svg`, `.html`/`.htm`,
  `.csv`, `.tsv`, `.json`, `.xlsx`), unifying visual and data-row oracle generation directly from the CLI and Docker
  image while refusing `.png` and guarding PDF-only archival/tagging flags.
- **SQL Server (`db-mssql`) out of the box in Release & Docker builds:** Enabled pure-Rust `tiberius` + `rustls`
  `mssql://` / `sqlserver://` support (`--features rpt-render-cli/db-mssql`) in all prebuilt GitHub Release archives
  and the signed multi-arch `scratch` Docker image (`ghcr.io/blueblock/rpt-forge:1.1.0`, `:1.1`, `:1`, `:latest`).
- **Signed multi-arch GHCR container publishing:** Added `.github/workflows/docker-publish.yml` and multi-arch
  `Dockerfile` (`linux/amd64` + `linux/arm64`) with SLSA build provenance and SPDX SBOM attestations.

### Estate Migration Tooling & MCP
- **Estate-scale audit (`rpt audit`):** Added `rpt audit <dir|file> [--json|--csv]` to scan directories of `.rpt` and
  `.rpt.kdl` reports into a migration-readiness matrix (tables, servers, subreports & nesting depth, parameters,
  formulas & errors, likely UFL calls, charts/cross-tabs/maps/alerts/OLAP/Flash, dynamic image formulas, pass-timing
  dependencies, non-pushed selection clauses, saved data, and decode coverage) with no SAP or database access.
- **Batch directory migration (`rpt migrate <dir> -o <out-dir>`):** Extended `rpt migrate` to recursively convert
  entire directories of `.rpt` files into mirrored `.rpt.kdl` files with per-file disk round-trip verification.
- **Collision-safe `rpt-kdl` sidecar assets:** Added an optional root `assets-dir="…"` property, relative-path
  traversal validation on both `assets-dir` and picture `source`, and automatic `<stem>.assets/` sidecar isolation
  across `rpt migrate`, `rpt kdl <out>`, and `rpt-mcp` `export_report`, while keeping legacy unprefixed `.rpt.kdl`
  files 100% backward-compatible.
- **Semantic & oracle diff (`rpt diff`):** Added structural `.rpt` / `.rpt.kdl` diffing (`rpt diff <a> <b>`) across
  SQL, tables/links, parameters, formulas, custom functions, grouping/summaries, layout, and subreports, plus
  `rpt diff --oracle <expected> <actual> [--tolerance <float>]` for CI data-row parity checks across CSV, TSV,
  `ExtractedRow[]` JSON, and flat JSON row arrays.
- **Fixture data inputs in `rpt-mcp` `render_report`:** Added `jsonPath`, `jsonData` (inline mock arrays/objects),
  `jsonTable`, `csvPath`, `csvData`, `csvDelimiter`, `xmlPath`, `xmlTable`, and `xsdPath` so AI migration workflows
  can run closed-loop visual and data-row oracles on data-less `.rpt` and `.rpt.kdl` files.
- **Enriched `rpt-mcp` `get_migration_brief`:** Added full `customFunctions` and `conditionalFormulas` bodies,
  `MapObject` inventory, dynamic `PictureObject.location_formula` entries, and an explicit `migrationRisks` risk
  summary.

### Formula Engine, Packaging & CI Hardening
- **`rpt-formula` builtin type-table completeness:** Added 12 missing Crystal builtin rows (`Date`, `DateTime`, `Time`,
  `Picture`, `Next`/`NextValue`, `Previous`/`PreviousValue`, `crCyan`/`crMagenta`, `RowCounter`, `TimeString`) to
  `types_table.rs`, eliminating false-positive unknown-function / UFL diagnostics across the corpus.
- **Expanded CI WASM compile gate (13 → 18 crates):** Added `rpt-render-svg`, `rpt-render-csv`, `rpt-render-xlsx`,
  `rpt-db-xml`, and `rpt-db-json` to the `wasm` job in `.github/workflows/ci.yml`.
- **crates.io packaging readiness:** Renamed `crates/metafile` package to `rpt-metafile` (preserving `[lib] name = "metafile"`),
  pinned all 24 publishable internal workspace dependency versions, added `scripts/publish-crates.sh`, and verified
  `cargo publish --workspace --dry-run` across all 30 publishable crates.

## [1.0.2] - 2026-12-26

Patch release fixing Crystal Reports parity bugs in `ToText` separator handling, multi-level Cross-Tab layout &
pagination, and large-sum currency rounding (uncovered by upgrading Solstice `R16` to a native 2-level nested Cross-Tab),
alongside `rpt-mcp` schema alignment and collapsible BYO-Agent prompts in the docs.

### Bug Fixes
- **`ToText(num, decimals, "")` empty thousands separator (`rpt-formula`):** Passed explicit `thousands_sep_override` and
  `decimal_sep_override` strings into `NumberFormat` so passing `""` suppresses thousands grouping (matching Crystal SP40
  on `FY 2021`–`FY 2023` in `16_revenue_crosstab` and fixing `2,023-08` → `2023-08` in `11_monthly_output_trend`).
- **Multi-level Cross-Tab template sizing & merged cells (`rpt-layout`):** Measured `data_row_h`, `data_col_w`, and
  `data_summaries` from the innermost row/column header template instead of the outer spanning header (restoring exact
  2-page Landscape pagination on `16_revenue_crosstab`), omitted interior dividers across vertically merged outer row
  headers and horizontally merged Grand Total / subtotal label cells (with symmetric multi-level column support and
  page-break continuation labels), and preserved byte-identical output for all single-level `1×1` cross-tabs.
- **Large-sum rounding precision (`rpt-format-value`):** Tightened `round_scaled`'s IEEE-754 midpoint ULP tolerance from
  `1e-12` to `4.0 * f64::EPSILON`, eliminating a 1-cent upward bias on `$694M–$10.1B` totals across `16_revenue_crosstab`
  (`$10,098,925,089.69`), `04_top10_customers`, `06_order_pipeline`, and `18_project_budget_vs_actual`.

### MCP, Docs & Corpus
- **`rpt-mcp` schema & instructions alignment:** Expanded the JSON Schema `dialect` enum on `get_sql` and
  `get_migration_brief` to advertise all 7 supported dialects (`postgres`, `mssql`, `db2`, `oracle`, `sqlite`, `mysql`,
  `odbc`), and updated `initialize` `SERVER_INSTRUCTIONS` to advertise `get_migration_brief`, `.rpt.kdl`,
  `anonymize_report`, and untrusted-data handling.
- **Collapsible BYO-Agent prompts:** Added copy-ready, security-hardened `<details>` AI prompts in `README.md`,
  `docs/guides/migrating-off-rpt.md`, and `docs/guides/headless-runtime.md`.
- **Solstice corpus (Delivery 007):** Upgraded `R16` (`tests/solstice/reports/executive/16_revenue_crosstab.rpt`) to a
  native 2-level nested `0x00a1` Cross-Tab and refreshed L1/L3 regression baselines.

## [1.0.1] - 2026-12-21

Patch release fixing four Crystal parity bugs uncovered by the expanded Solstice probe corpus (`P28`–`P32`, `P34`) and
refreshing the `kdl` / MSRV toolchain floor.

### Bug Fixes
- **`rpt-reader` UTF-8 slicing panic (`is_custom_function_body`):** Fixed a panic when byte index 8 of a formula body
  landed inside a multi-byte UTF-8 character (e.g., Unicode/CJK/RTL literals) by checking the ASCII `"function"` prefix
  on `&[u8]` before slicing `&body[8..]`.
- **Multi-section `ReportHeader` pagination:** Honored `new_page_after`, `new_page_before`, `suppress_if_blank`, and
  vertical overflow between sibling `ReportHeader` sections in `rpt-layout`, and kept Report-Header-only pages free of
  Page Header/Footer (matching Crystal SP40 on `34_music_sheet_and_typefaces`).
- **Live-DB subreport query cache collisions & group chart fallback:** Included sorted `rpt_query::used_database_fields`
  in `LiveScopeData` (`rpt-render`) and `PgScopeData` cache keys so distinct subreports sharing the same table schema
  but projecting different columns never receive another subreport's pruned rowset (fixing empty charts on
  `NumericAxis` and `SemiMonthly`/`Quarterly`/`SemiAnnually`/`Annually` date-period subreports). Also aligned
  `chart_series` with `chart_series_multi` by falling back to `chart.definition.{data_refs,category_refs}` when bare
  chart bindings are empty.
- **`Suppress If Blank` sections with bordered empty fields:** Updated `section_is_blank` in `rpt-layout` so a
  `FieldObject` evaluating to NULL/empty text is treated as blank even when styled with a static border or tint fill,
  suppressing stray blank-row border bars (matching Crystal SP40 on `28_richtext_running_totals` `Details b`).

### Corpus & Dependencies
- Ingested Solstice Deliveries 004–006 (`28_richtext_running_totals` with all 6 native `#RT` fields placed, plus new
  probes `29_charts_3d_and_numeric_axis`, `30_chart_edge_cases`, `31_report_alerts`, `32_layout_stress`, and
  `34_music_sheet_and_typefaces`), expanding the blessed PostgreSQL L3 regression corpus to 72 reports.
- Upgraded `kdl` to `6.7.1`, bumped workspace MSRV to Rust `1.95`, and refreshed `THIRD-PARTY-NOTICES.md`.

## [1.0.0] - 2026-12-20

First stable **v1.0.0** general-availability release of **rpt-forge** — a vendor-independent, pure-Rust Crystal Reports
(`.rpt`) runtime, verification oracle, and open-format migration bridge.

### Changes Since `1.0.0-rc.1`
- **`rpt-viewer` engine parity:** Added first-class `.rpt.kdl` support to the Windows desktop viewer (File Open filter,
  drag-and-drop, welcome screen, and help overlay) and wired `--font-dir <DIR>` (mutually exclusive with
  `--system-fonts`) into both layout and PDF export with unit tests.
- Verified end-to-end `rpt migrate`, direct `.rpt.kdl` rendering, `MapObject` choropleth PDF export, multi-dialect
  (`postgres`, `db2`, `oracle`) SQL extraction, and SLSA build provenance attestation verification on release archives.

Includes every feature, parity fix, API hardening change, and workflow guide shipped in `1.0.0-rc.1` below.

## [1.0.0-rc.1] - 2026-12-20

First **v1.0 release candidate**, closing the remaining Priority 1 runtime parity items, consolidating the regression
corpus onto the 28/28 Solstice suite, hardening `1.0` public error APIs, and shipping end-to-end operational and
migration playbooks.

### Engine, Layout & Chart Parity
- **Geographic `MapObject` choropleth rendering:** Added pure-Rust, WASM-safe choropleth tile-map rendering in
  `rpt-layout` (50 US states + DC 11×8 tile grid, 13 Canadian provinces/territories 7×4 tile grid, and a ranked
  regional choropleth fallback with 5-tier color scale and legend), removing `Map` from unsupported-object diagnostics.
- **`0x0126 ChartDataLayout` detail-label decoding & group-scoped Gantt charts:** Added full field-table coverage for
  `0x0126` in `rpt-reader` (extracting `"For each record"` label fields such as `project_task.name` / `orders.id`),
  scoped group-band Gantt charts to the enclosing group's rows, and expanded Crystal's `"For @<field>"` /
  `"For @@<formula>"` group chart auto-subtitles across all chart families.
- **Cross-tab per-position total conditional formatting:** Split `CrossTabTemplate` total formulas into distinct
  `col_total_cell_conds`, `row_total_cell_conds`, and `grand_total_cell_conds` matched by grid position so column-total
  `GridRowColumnValue` formulas are never masked by corner grand-total templates.
- **Scatter & Gantt axis range parity:** Added negative-X scatter support (with a zero reference line) and manual axis
  min/max range overrides for scatter (`series_axis_auto_range = false`) and Gantt (`value_axis_auto_range = false`).
- **Running totals, hierarchy & SQL pruning:** Added conditional `OnFormula` running-total evaluation/reset support,
  hierarchical `KeepGroupTogether` pagination fixes, and SQL expression table pruning in `rpt-query`.

### Corpus Consolidation & Testing
- Ingested Solstice delivery `002b` (native Crystal Designer `0x00a1` Cross-Tab R05 and date-bound per-project Gantt
  R17), anonymized both fixtures, and blessed L1/L3 baselines.
- Retired legacy `tests/meridian/` and `apps/meridian-seed/` in favor of the complete 28/28 Solstice corpus, trimming
  the workspace to 32 crates.

### Public API & Documentation
- Marked the remaining two core public error enums `#[non_exhaustive]` (`rpt_render::LoadError` and
  `rpt_formula::EvalError`) for `1.0` semver stability, verified with zero `rustdoc` warnings across all 29 library
  crates.
- Added practical end-to-end workflow playbooks:
  - [`docs/guides/headless-runtime.md`](docs/guides/headless-runtime.md) — running `.rpt` portfolios headless in
    Linux/Docker CI (`--db`, `--json`/`--csv`, `--xml`/`--xsd`, `--font-dir`, `--image-dir`, PDF/A & PDF/UA).
  - [`docs/guides/migrating-off-rpt.md`](docs/guides/migrating-off-rpt.md) — migrating `.rpt` estates off Crystal using
    `rpt migrate`, `.rpt.kdl`, `rpt sql`, `rpt-mcp`, and closed-loop oracle parity verification.

### Dependencies & CI
- Upgraded `rusqlite` to `0.44.0`, `rustls` to `0.23.49` (migrating `rpt-db-postgres` to
  `ClientConfig::builder_with_provider()`), `tokio` to `1.54.2`, `similar` to `3.3.0`, and refreshed pinned GitHub
  Actions.
- Updated `.github/workflows/ci.yml` to automatically mark `-rc.` / prerelease version tags with `--prerelease` on
  GitHub Releases, and refreshed `THIRD-PARTY-NOTICES.md`.

## [0.6.0] - 2026-12-16

### Open-Format Migration Bridge (`.rpt.kdl`, CLI & MCP)
- **Bidirectional `rpt-kdl` (Stages 1 & 1B):** Added full `.rpt.kdl` parsing (`from_kdl_str`, `from_kdl_str_with_assets`)
  and render-fidelity projection covering `ChartDefinition`, `Paragraph` indent/line-spacing/alignment, embedded field
  formats, `CrossTabDimension.period` & `CrossTabObject.grid_format`, `FormulaField.null_treatment`,
  `Group.hierarchical_options`, drawing shapes, mixed-font paragraph inheritance, and `SummaryInfo` timestamps — proven
  to exact Page-IR equality across 183/183 valid corpus reports (`kdl_corpus_roundtrip`).
- **Direct `.rpt.kdl` execution & `rpt migrate` (Stage 2):** Added first-class `.rpt.kdl` / `.kdl` loading (with
  sidecar asset hydration) across `ReportDocument::load`, `rpt-render`, and `rpt-mcp`, plus
  `rpt migrate <input.rpt> -o <out.rpt.kdl>` with post-write round-trip verification and `--json` CI reporting.
- **`rpt-mcp` migration & sandboxing:** Added `get_migration_brief` (recursive tables, joins, SQL, Add Command SQL,
  parameters, validated formulas, summaries, running totals, groups/sorts, layout inventory, charts, cross-tabs, and
  subreport links) and sandboxed `imageDir` on `render_report`.
- **Reproducible container fonts:** Added `FontSource::Dir` / `--font-dir <dir>` across `rpt-text`, `rpt-render`,
  `rpt-render-cli`, and `rpt-mcp`.

### Data Sources & Enterprise SQL Dialects
- **IBM DB2 & Oracle SQL dialects:** Added `Dialect::Db2` and `Dialect::Oracle` across `rpt-query`, `rpt sql`, `rpt-mcp`,
  and `rpt-db-odbc::detect_dialect` (including IBM DB2 / IBM i / iSeries and Oracle ODBC driver auto-detection).
- **Stored-procedure routing:** Routed `QESession` stored-procedure tables through `rpt-query` across PostgreSQL, MSSQL,
  DB2, Oracle, MySQL, ODBC, and SQLite.
- **Host-pushed JSON & CSV sources:** Upgraded `rpt-db-json` with `parse_any`, `QESession` schema coercion, multi-table
  joins, and subreport `ScopeData`, and wired `--json`, `--json-table`, `--csv`, and `--csv-delimiter` (including `-`
  stdin piping) into `rpt-render`.

### Engine, Layout & PDF Parity
- **UAX #9 RTL BiDi PDF rendering:** Added `unicode-bidi` visual reordering and explicit `RightToLeft` shaping in
  `rpt-render-pdf` with a zero-overhead LTR fast path.
- **Dynamic `PictureObject.location_formula`:** Added WASM-safe opt-in `ImageResolver` in `rpt-layout` / `rpt-render`,
  wired to sandboxed `--image-dir` in `rpt-render-cli` (canonicalized root confinement + Windows basename fallback) and
  `imageDir` in `rpt-mcp`.
- **Multi-level N×M cross-tabs:** Bound all enclosing row/column axis levels for `GridRowColumnValue` and
  `CurrentFieldValue` across data, subtotal, total, and header conditional formatting formulas.
- **Charts & pagination:** Fixed scatter/bubble/stock chart `definition` fallbacks, Gantt chart grouped numeric series,
  RTL glyph-range handling, keep-together pagination, and summary SQL field collection.

### Testing & Corpus
- Completed the **28/28 Solstice Energy & Grid Systems** synthetic reporting corpus (`tests/solstice/`,
  `apps/solstice-seed`, PostgreSQL init hooks, and `docs/project/solstice-corpus-requirements.md`), blessed across L1
  (`json_baseline`) and L3 (`postgres_fixtures`), and updated `README.md` (`docs/assets/example-render.png`) to showcase
  `hardware/02_equipment_catalog.rpt`.
- Added property-based invariant tests (`proptest`) for `rpt-formula` and `rpt-format-value`.

### Dependencies, Security & CI
- Upgraded `serde_json` to `1.0.157` (resolving `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`),
  `serde` to `1.0.230`, `cfb` to `0.17.0`, `postgres` to `0.19.15`, `sea-query` to `1.0.2`, `windows` to `0.101.0`, `rustls` to `0.23.47`, `tokio-util` to `0.7.20`, and `similar` to `3.2.1`.
- Added `rustdoc` lint gating (`RUSTDOCFLAGS=-D warnings`), `cargo-deny` license/advisory enforcement, workspace SPDX
  SBOM release uploads + signed SBOM attestations, `zizmor` workflow linting, OpenSSF Scorecard, weekly `cargo-llvm-cov`
  coverage, `Swatinem/rust-cache`, Dependabot grouping/cooldown, and `cargo-fuzz` targets (`fuzz_rpt_reader`,
  `fuzz_formula`, `fuzz_metafile`), plus Docker `rust:1.92-slim-bookworm` SHA-256 pinning.
- Hardened OOM allocation paths in `metafile` and `rpt-reader` field-table decoding uncovered by fuzzing.

### Documentation & Repository Hygiene
- Locked in the focused `.rpt` runtime & migration-bridge mission in `docs/project/roadmap.md`.
- Synced workspace architecture, build, pipeline, CLI, saved-data, Page IR, Solstice requirements, testing-parity, and
  formula-engine documentation across `docs/` and `CONTRIBUTING.md` (including clean-room policy and PR attestation).
- Added [`apps/rpt-viewer/README.md`](apps/rpt-viewer/README.md), [`apps/rpt-cli/README.md`](apps/rpt-cli/README.md),
  [`apps/rpt-render-cli/README.md`](apps/rpt-render-cli/README.md), [`fuzz/README.md`](fuzz/README.md), `SECURITY.md`,
  `CHANGELOG.md`, and GitHub issue/PR templates, and refreshed `THIRD-PARTY-NOTICES.md`.

## [0.5.0] - 2026-12-06

Independent **rpt-forge** launch under [`BlueBlock/rpt-forge`](https://github.com/BlueBlock/rpt-forge), evolving from
the pure-Rust `.rpt` decoder, formula engine, and PDF renderer foundation of `MrSrsen/rpt-rs` and `davidkhala/rpt-rs`.

### Highlights
- **Project Identity & Security:** Established **rpt-forge** branding, custom banner/assets, `SECURITY.md` vulnerability
  reporting policy, upstream Acknowledgments, and automated cross-platform release packaging with SLSA build provenance
  attestations and `THIRD-PARTY-NOTICES.md`.
- **Applications (`apps/`):**
  - **`rpt-viewer`** — Native Windows HiDPI Win32 GDI desktop viewer with page thumbnails, Crystal-style Group Tree
    outline, click-to-inspect object panel, zoom, live search, interactive Print Preview, native printing, and
    multi-format export (PDF, SVG, HTML, CSV, JSON, XLSX).
  - **`rpt-mcp`** — Pure-Rust stdio Model Context Protocol (MCP) server exposing 18 tools for inspecting, searching,
    validating, evaluating, exporting, rendering, and anonymizing `.rpt` files with mtime caching.
  - **`rpt-render`** — Added `--xml` / `--xsd` / `--xml-table` ADO.NET DataSet input and `--crystal-font-scale`.
- **Multi-Format Output Backends:**
  - **`rpt-render-svg`** — Pure-Rust, WASM-portable SVG and self-contained HTML preview backends.
  - **`rpt-render-xlsx`** — Pure-Rust, zero-new-dependency, WASM-portable Excel (`.xlsx` / OOXML) workbook backend.
  - **`rpt-render-csv`** — Pure-Rust, WASM-portable CSV, TSV, and JSON row-extraction backends.
  - **`rpt-render-winprint`** — Native Windows GDI printing `PageBackend`, printer enumeration, and offscreen HDC
    renderer.
- **Expanded Data Sources & Text Stack:**
  - **`rpt-db-xml`** — Pure-Rust, WASM-portable XML / ADO.NET DataSet `RowSource` with XSD schema typing.
  - **`rpt-db-json`** — Pure-Rust, WASM-portable JSON and CSV `RowSource` adapters.
  - **`rpt-db-odbc`** — Native Windows ODBC 3.8 `RowSource` (System/User DSNs, Windows Auth SQL Server, Access, Oracle).
  - **`rpt-text-directwrite`** — Native Windows DirectWrite `TextLayout` implementation.
- **Decoder, Formulas, Metafiles & Layout Parity:**
  - Full **EMF**, embedded **EMF+ (GDI+)**, and **WMF** vector playback in `metafile`.
  - Packed+memo saved-data rowset decoding, geographic `MapObject` decoding, `PromptManager` `PromptGroup` definitions,
    report alerts, and object hyperlink PDF URI annotations.
  - **`UflRegistry` / `UflContext`** User Function Library support (with bundled pure-Rust example UFLs) and expanded
    Crystal/Basic formula builtins.
  - Expanded chart rendering (16 chart families including 3D riser/surface, Gantt, gauge, funnel, scatter, bubble,
    radar, stock, histogram) and nested cross-tab pivoting.

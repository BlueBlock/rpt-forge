# Solstice Corpus — Requirements & Authoring Contract

This document defines the requirements for the **Solstice Energy & Grid Systems** (`solstice`) synthetic reporting
corpus — the next-generation test and example corpus for `rpt-forge`. It serves as the authoritative contract between
the `rpt-forge` repository (which owns the seed generator, schema, test harnesses, and baselines) and report authoring
(which builds and updates `.rpt` files in Crystal Reports Designer).

> **Related files:**
> - [`tests/solstice/README.md`](../../tests/solstice/README.md) — fictional company story, divisions, and data signals.
> - [`tests/solstice/SCHEMA.md`](../../tests/solstice/SCHEMA.md) — canonical database table and field catalog.
> - [`tests/solstice/template/STYLE.md`](../../tests/solstice/template/STYLE.md) — brand tokens, US Letter geometry, and base template recipe.
> - [`tests/solstice/MANIFEST.toml`](../../tests/solstice/MANIFEST.toml) — machine-readable registry of all 36 reports, phasing, parameters, and status.

---

## 1. Goals & Repository Boundary

1. **Original, self-contained fictional domain:** **Solstice Energy & Grid Systems** is a clean-energy utility,
   grid-operations, and hardware/metering supplier. Everything in the corpus is synthetic and safe to publish.
2. **Schema-first contract:** `rpt-forge` owns the deterministic Rust seed generator (`apps/solstice-seed/`) and its
   generated DDL (`apps/solstice-seed/schema.sql`). Report authors load that exact SQL into a staging PostgreSQL
   database so Crystal Reports Designer's `Verify Database` binds cleanly without drift.
3. **Clean-room artifact handoff:** Only finished, sanitized `.rpt` files, portable SQL, deterministic Rust seed code,
   vector/raster brand assets, and baselines are committed to `rpt-forge`. External authoring scripts, local ODBC
   configuration, staging dumps, and Crystal Designer scratch exports stay outside this repository.
4. **Replacement of legacy Meridian corpus *(Complete)*:** The Solstice corpus ran side-by-side during authoring and has
   now fully replaced `tests/meridian/` + `apps/meridian-seed/`, with all 36 reports + base template blessed across L1,
   `rpt-kdl` round-trip, and L3 PostgreSQL Page IR, and the public `README.md` showcase switched to Solstice.

---

## 2. `.rpt` Sanitization & Intake Gate

Every `.rpt` file delivered to `tests/solstice/` (including the base template and every report) **must** satisfy all
checks below before it is committed:

| Check | Requirement | Verification |
| --- | --- | --- |
| **Document Summary Info** | Author set to `BlueBlock` (or blank); Company set to `Solstice Energy & Grid Systems`; no personal names, OS usernames, or machine hostnames. | Inspect `rpt json-dump` output. |
| **Zero Host Paths** | No absolute OS paths (`C:\...`, `/Users/...`, `/home/...`) or UNC paths anywhere in the report. All logos and static images must be **embedded**, not linked by file path. | Search `rpt json-dump` for `:\`, `\\`, `/Users/`, `/home/`. |
| **Generic DB Connection** | Server/host set to `localhost`, database/DSN set to `solstice`, schema set to `public` (PostgreSQL). No hardcoded credentials or private hostnames. | Inspect database/connection block in `rpt json-dump`. |
| **No Printer Mode** | Page Setup → **No Printer (optimize for screen display)** enabled on all reports so page geometry is identical across platforms and CI runners. | Inspect print options in `rpt json-dump`. |
| **Saved Data Policy** | Standard corpus reports are saved **without** saved data (*File → Save Data with Report* unchecked) so `--db` live rendering is exercised. Only dedicated saved-data probes carry embedded rows. | Check saved-records stream in `rpt json-dump`. |
| **Deterministic Ordering** | Every detail band and group must define an explicit sort or group order (PostgreSQL does not guarantee fetch order). | Re-run render against fresh DB seed; Page IR must be byte-identical. |
| **Frozen Reference Date** | Relative-date formulas use `{?AsOfDate}` (or `CurrentDate`/`Now`, which the test harness freezes via `AS_OF_UNIX`) so baselines never drift over calendar years. | Verify aging/date buckets remain stable under frozen clock. |

### Intake command sequence (run before committing any new or updated `.rpt`)

```sh
# 1. Decode and audit metadata / host-path hygiene
cargo run -p rpt-cli -- json-dump tests/solstice/reports/<division>/<name>.rpt > /tmp/audit.json

# 2. Verify no host paths or unexpected identifiers leaked into the binary
#    (check author/company, database server/DSN, image paths, print options)

# 3. Bless L1 JSON decode baseline
RPT_BLESS=1 cargo test -p rpt-cli --test json_baseline

# 4. Bless L3 Page IR baseline against local Postgres (port 55432)
RPT_DB_URL=postgres://rpt:rpt@localhost:55432/rptfixtures \
  RPT_BLESS=1 cargo test -p rpt-render --test postgres_fixtures
```

---

## 3. Data Model & Deterministic Seed Generator Requirements

The seed generator lives at `apps/solstice-seed/` and emits portable SQL from a single fixed PRNG seed (`SEED = 0x53_4f_4c_53_54_49_43_45`, `"SOLSTICE"`). Running it twice with identical flags must yield byte-identical output.

### Tiers & dialects
- **`small` tier** (~10k rows in `telemetry_event`, the largest table) — committed to `tests/solstice/sql/solstice.sql` for fast CI runs.
- **`large` tier** (~1M rows in `telemetry_event`) — generated on demand for query, memory, and pagination benchmarks.
- **Dialects:** `--dialect postgres` (primary CI contract) and `--dialect sqlite` (local portability), plus `--ddl-only` to regenerate `apps/solstice-seed/schema.sql`.
- **Idempotent DDL:** Every seed starts with `DROP TABLE IF EXISTS ... CASCADE` (or safe drop order) so the harness can re-apply it cleanly before each fixture.

### Required Crystal data types & schema patterns
1. **Types:** `INTEGER`/`BIGINT` keys; `NUMERIC(p,s)` with positive, zero, and negative values (credits/adjustments); `DATE`; at least one true `TIMESTAMP` column (`telemetry_event.event_time`); `BOOLEAN` flags; short `VARCHAR` codes and long multi-paragraph descriptions (`CanGrow`); explicit nullable columns (`IsNull`/`HasValue`); deterministic generated PNGs in `BYTEA`/`BLOB` columns (equipment images, employee portraits, contractor/supplier/customer logos).
2. **Hierarchies & joins:**
   - 4-level **geo hierarchy** (`region` → `country` → `state_province` → `city` with `latitude`, `longitude`, `population`).
   - 3-level self-referencing **product category hierarchy** (`product_category.parent_id`, `depth`).
   - Self-referencing **org hierarchy** (`department.parent_id`, `employee.manager_id`).
   - **Hardware commercial chain** (`sales_order` → `order_line`, `invoice` → `invoice_line` → `payment`, multi-currency + `exchange_rate`).
   - **Generation & dispatch chain** (`site`, `contractor` → `service_unit`, `work_order` → `job_stage` → `telemetry_event` + `operating_charge`), including aliased multi-FK joins (`dispatch_site_id` & `target_site_id` → `site`).
   - **Helper SQL views** (`tests/solstice/sql/pg-init/25-solstice-views.sql`) for per-row aggregates (`invoice_payment_totals`) and latest-FX lookups (`exchange_rate_latest`).
3. **Deliberate statistical signals (so every chart & Top-N tells a real story):**
   - **Pareto ~80/20** customer revenue split → Top-N accounts & `% of Grand Total`.
   - **Seasonal demand curve** (Q4 hardware order surge) → line/area trends.
   - **Mid-year heatwave price spike** in `market_price` (OHLC + volume) and `PEAK_DISPATCH` `operating_charge` rows → Stock/OHLC & stacked bars.
   - **One chronically under-performing contractor** (`contractor_id = 1`) in `contractor_scorecard` → Radar & Gauge outlier.
   - **Right-skewed outage restoration duration** (`actual_restore - actual_dispatch`) → Histogram & Scatter/Bubble.
   - **Multi-year solar/wind/storage expansion program** (`project` → `project_task` with dependencies and `% complete`) → Gantt chart.

See [`tests/solstice/SCHEMA.md`](../../tests/solstice/SCHEMA.md) for the complete table-by-table contract.

---

## 4. Visual Identity & Base Template

- **Page geometry:** **US Letter (8.5 × 11 in = 12240 × 15840 twips)**, 0.5 in (720 twips) margins on all four sides → **10800 twips** (7.5 in) usable width. Landscape overrides (`15840 × 12240 twips`) are explicitly marked in `MANIFEST.toml`.
- **Brand palette:** Deep Slate `#1B2A38` (primary), Solar Amber `#D97706` (accent), Sage `#2D6A4F` (positive/secondary), Charcoal `#222222` (body), Muted Slate `#64748B` (footers), Warm Light `#F4F6F8` (zebra fill), Alert Crimson `#B91C1C` (negatives/breaches).
- **Base template:** `tests/solstice/template/solstice_template.rpt` carries the embedded brand logo (`solstice_logo.png` rendered from `solstice_logo.svg`), wordmark `"SOLSTICE ENERGY & GRID SYSTEMS"`, `@ReportTitle` formula, accent rule, and shared `Page N of M` footer. Every report is derived via *File → Save As* from this template.

Full typography, formatting masks, and step-by-step template build instructions live in [`tests/solstice/template/STYLE.md`](../../tests/solstice/template/STYLE.md).

---

## 5. Phased 36-Report Coverage Matrix

All 36 reports are tracked in [`tests/solstice/MANIFEST.toml`](../../tests/solstice/MANIFEST.toml). Authoring landed across
Phase 1 (6 flagship reports), Phase 2 (22 parity + gap-filler reports), and 8 extended probes (`P29`–`P32`, `P34`–`P37`)
covering 3-D charts, chart edge cases, alerts, layout stress, typeface/charset fallback, 2×2 nested cross-tabs,
cross-tab charts, dynamic picture formulas, and custom functions.

### Phase 1 — Flagship Core (6 reports, **blessed**)

| ID | Path | Orientation | Primary Features Exercised |
| --- | --- | --- | --- |
| **R01** | `hardware/01_customer_statement.rpt` | Portrait | Multi-value + Date + Currency `{?Params}`, per-group **linked subreport** (0, 3, and 10 child invoices), `New Page After`, aging formulas, underlay logo |
| **R02** | `hardware/02_equipment_catalog.rpt` | Portrait | **README flagship** — 3-level nested category groups, per-row `BLOB` equipment image, `CanGrow` technical specs, multi-currency formatting, conditional high-voltage badge, deferred `Page N of M` |
| **R05** | `hardware/05_invoice_aging_crosstab.rpt` | Landscape | Dynamic Cross-Tab, `DateDiff` aging buckets, conditional overdue styling, row/column totals |
| **R09** | `generation/09_contractor_scorecard.rpt` | Portrait | **Radar chart** + **Gauge chart**, SLA target threshold, conditional Alert Crimson highlight on outlier contractor #1 |
| **R15** | `executive/15_executive_dashboard.rpt` | Landscape | Multi-chart composite executive layout, KPI summary cards, multiple **unlinked subreports** |
| **R17** | `projects/17_capital_build_gantt.rpt` | Landscape | **Gantt chart** (planned vs. actual bars, phases, `% complete`), nullable `actual_end_date` |

### Phase 2 — Full Parity + Gap-Filler Probes (22 reports, **blessed**)

#### Hardware (3 remaining)
- **R03** `hardware/03_revenue_by_region_rep.rpt` (Portrait) — Multi-page (5+ pp), repeating group headers `"(continued)"`, brought-forward running subtotals, `Keep Group Together`, zebra striping.
- **R04** `hardware/04_top10_customers.rpt` (Portrait) — Group Sort Expert Top-N + "Others", `% of Grand Total`, Pareto bar chart.
- **R06** `hardware/06_order_pipeline.rpt` (Portrait) — Funnel chart, `Switch`/`Select Case` status formulas, ordered stage lookup.

#### Generation & Telemetry (7 remaining)
- **R07** `generation/07_operations_manifest.rpt` (Landscape) — High-complexity perf stress report: aliased multi-FK joins, 5–7 nested groups, high row volume at `large` tier.
- **R08** `generation/08_telemetry_event_detail.rpt` (Portrait) — True `TIMESTAMP` formatting, nullable `ambient_temp_c` (`IsNull`/`HasValue`), `CanGrow` operator notes.
- **R10** `generation/10_outage_duration_analysis.rpt` (Portrait) — **Histogram** (right-skewed restoration hours), **Scatter** + **Bubble** charts (MW lost × duration × customer impact).
- **R11** `generation/11_monthly_output_trend.rpt` (Portrait) — **Line** + **Area** charts, seasonal peak curve, monthly date-part grouping.
- **R12** `generation/12_generation_mix_split.rpt` (Portrait) — **Pie** + **Doughnut** charts across energy sources (Solar, Wind, Battery, Hydro) with percentages and legends.
- **R13** `generation/13_energy_spot_prices.rpt` (Portrait) — **Stock (OHLC)** chart + traded MWh volume, 4-decimal price formatting, mid-year heatwave spike.
- **R14** `generation/14_operating_charge_breakdown.rpt` (Portrait) — **Stacked Bar / Column** chart, itemized operating charge series, `% of group` subtotals.

#### Executive & Projects (3 remaining)
- **R16** `executive/16_revenue_crosstab.rpt` (Landscape) — Native 2-level nested `0x00a1` Cross-Tab (`region × country` rows × `energy_source × year` columns) spanning horizontal and vertical page breaks, FX conversion via `exchange_rate_latest`.
- **R18** `projects/18_project_budget_vs_actual.rpt` (Portrait) — Clustered comparison bar chart, variance formulas, conditional Alert Crimson fill on over-budget projects.
- **R19** `projects/19_employee_directory.rpt` (Portrait) — **Hierarchical Grouping** (`employee.manager_id` self-reference with progressive indent), per-row `BLOB` portrait photo.

#### Feature Isolation Probes (9 total: 6 parity + 3 new)
- **P20** `probes/20_basic_syntax.rpt` — Crystal Basic Syntax (`formula = ...`, loops, `Select Case`, local variables).
- **P21** `probes/21_string_functions.rpt` — String & formatting library (`Mid`, `InStr`, `Split`, `Replace`, `ToText`, `ProperCase`, `Picture` masks).
- **P22** `probes/22_shared_variables.rpt` — 3-pass evaluation (`WhileReadingRecords`/`WhilePrintingRecords`) and `Shared` variables passed between main report and subreport.
- **P23** `probes/23_summary_ops.rpt` — Full summary operator family (`Sum`, `Average`, `Count`, `DistinctCount`, `Maximum`, `Minimum`, `Median`, `StdDev`, `NthLargest`, `WeightedAverage`).
- **P24** `probes/24_sql_expression_view.rpt` — Crystal SQL Expressions (`{%Expr}`) and raw SQL Command data sources.
- **P25** `probes/25_reset_page_number.rpt` — `Reset Page Number After`, `Suppress Blank Section`, `Underlay Following Sections`, `Print at Bottom of Page`.
- **P26** `probes/26_multicolumn_labels.rpt` *(New)* — Multi-column detail layouts (*Format with Multiple Columns*, Across-then-Down and Down-then-Across customer/contact labels).
- **P27** `probes/27_conditional_format_matrix.rpt` *(New)* — Formula-driven font color, background fill, border styles, `Suppress`, rotated text, and dynamic hyperlinks.
- **P28** `probes/28_richtext_running_totals.rpt` *(New)* — Rich-text / HTML-interpreted text fields plus conditional Running Totals (`Evaluate on Formula`, `Reset on Group`).

#### Extended Feature Probes (8 additional reports, **blessed**)
- **P29** `probes/29_charts_3d_and_numeric_axis.rpt` — 3-D Riser/Surface chart presets, depth-effect Area, and Numeric-Axis subreport charts.
- **P30** `probes/30_chart_edge_cases.rpt` — 100% stacked bar, negative zero-crossing bar, null-bucket pie, and four calendar date-period chart subreports (semimonthly, quarterly, semiannually, annually).
- **P31** `probes/31_report_alerts.rpt` — Report Alerts base report with signed invoice amounts (baseline fixture for alert formula/record probes).
- **P32** `probes/32_layout_stress.rpt` — Layout stress matrix exercising `KeepTogether`, `CanGrow`, `UnderlayFollowing`, `NewPageAfter`, 0/1/58-row linked subreports, and Unicode/RTL edge strings.
- **P34** `probes/34_music_sheet_and_typefaces.rpt` — Multi-section `ReportHeader` `NewPageAfter`, dense `LineObject` musical staves, symbol/barcode font references, and Unicode CJK/Indic/Arabic/Hebrew/Cyrillic/Greek fallback coverage.
- **P35** `probes/35_multilevel_crosstab_and_chart.rpt` — 2×2 nested stacked-measure Cross-Tab, `Suppress Subtotal` + `Suppress Label` column collapse, and a Cross-Tab-bound subdivided multi-series Bar Chart.
- **P36** `probes/36_dynamic_picture_and_crosstab_cond.rpt` — `PictureObject` `Graphic_Location` condition formula with embedded fallback and conditionally formatted native Cross-Tab (`CurrentFieldValue` + `GridRowColumnValue`).
- **P37** `probes/37_custom_functions_and_wide_crosstab.rpt` — Report Custom Functions (`0x0076`), group-scoped `GF1` Cross-Tab, and 36-month horizontal-overflow Cross-Tab with `Repeat Row Labels`.

---

## 6. Change-Request & Migration Workflow

### Requesting new reports or revisions
1. Update [`tests/solstice/MANIFEST.toml`](../../tests/solstice/MANIFEST.toml) (add or edit the report entry's `status`, `features`, `params`, or `notes`).
2. If a schema change is required, update `apps/solstice-seed/`, regenerate `apps/solstice-seed/schema.sql` and `tests/solstice/sql/solstice.sql`, and update `tests/solstice/SCHEMA.md`.
3. Provide the updated `MANIFEST.toml` entry + `schema.sql` + `solstice.sql` to the report authoring workflow.
4. On delivery of each `.rpt`, run the Section 2 sanitization audit, bless L1 + L3 baselines, and mark the report `status = "blessed"` in `MANIFEST.toml`.

### Cutover from Meridian to Solstice
1. **Scaffold (done):** Docs, schema contract, style guide, vector logo, and `MANIFEST.toml` live in `tests/solstice/`.
2. **Seeder & Harness Wiring (done):** `apps/solstice-seed/`, `tests/solstice/sql/solstice.sql` + `pg-init/`, and `solstice` registration in `apps/rpt-cli/tests/json_baseline.rs`, `crates/rpt-render/tests/postgres_fixtures.rs`, and `docker-compose.yml` are committed.
3. **Phase 1 Landing (done):** `solstice_template.rpt` + all 6 Phase 1 flagship reports are blessed across L1 and L3, and `README.md` + `docs/assets/example-render.png` showcase `hardware/02_equipment_catalog.rpt`.
4. **Phase 2 & Extended Probes Completion (done):** All 36 Solstice reports + base template are anonymized and blessed across L1 (JSON decode), `rpt-kdl` round-trip, and L3 (PostgreSQL Page IR).
5. **Meridian Retirement (done):** `tests/meridian/` and `apps/meridian-seed/` have been retired and removed from the workspace.

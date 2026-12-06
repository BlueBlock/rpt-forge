# Solstice Energy & Grid Systems — synthetic reporting corpus

> **Everything here is fictional.** Solstice Energy & Grid Systems (`SOL`) is an invented clean-energy generation and
> grid-hardware group created solely to give `rpt-forge` a coherent, deterministic, clean-room dataset for realistic
> Crystal Reports rendering tests and public examples. No real companies, people, customers, or data are represented.
> Safe to commit and publish.

This directory documents the synthetic company, its database contract, its visual style guide, and the phased
28-report manifest.

- **[`README.md`](README.md)** (this file) — company story, divisions, and deliberate statistical signals.
- **[`SCHEMA.md`](SCHEMA.md)** — canonical 39-table + 2-view contract matching [`apps/solstice-seed/schema.sql`](../../apps/solstice-seed/schema.sql).
- **[`MANIFEST.toml`](MANIFEST.toml)** — machine-readable registry of all 28 reports (Phase 1 & Phase 2), tables,
  parameters, feature coverage, and landing status.
- **[`template/STYLE.md`](template/STYLE.md)** — brand color tokens, typography, US Letter geometry, and base template
  recipe.
- **[`docs/project/solstice-corpus-requirements.md`](../../docs/project/solstice-corpus-requirements.md)** — full
  authoring, sanitization, and migration contract.

---

## The company

**Solstice Energy & Grid Systems (`SOL`)** is an independent clean-energy generation and grid-hardware group founded in
**1994** in **Denver, Colorado**. Operating across **five service regions** (`NAM` North America, `EUR` Europe,
`APAC` Asia Pacific, `LATAM` Latin America, and `MEA` Middle East & Africa), Solstice combines three divisions:

1. **Solstice Generation (`generation/`)** — operates utility-scale solar parks, wind farms, battery energy storage
   yards (`BESS_YARD`), grid substations, and hydro plants (`site`, `contractor`, `service_unit`). Executes multi-stage
   maintenance/outage `work_order`s (`job_stage`), emits high-volume timestamped `telemetry_event` frames, records
   itemized `operating_charge`s, tracks daily OHLC `market_price` indices, and publishes monthly
   `contractor_scorecard` grades.
2. **Solstice Hardware (`hardware/`)** — engineers and sells utility inverters, transformers, smart meters, switchgear,
   and battery racks (`product`) organized in a 3-level `product_category` hierarchy, sourced from global `supplier`s.
   Sells to B2B utility, industrial, and data-center `customer` accounts with multi-currency `sales_order`s,
   `order_line`s, `invoice`s (including negative credit memos), `invoice_line`s, and `payment`s reconciled via monthly
   `exchange_rate`s.
3. **Solstice Capital Build (`projects/`)** — builds new solar parks, BESS yards, wind expansions, and interconnects.
   Each `project` tracks `budget` vs. `actual_spend` and dependency-linked `project_task` schedules with planned/actual
   dates and `pct_complete` for Gantt and budget-variance reporting.

Plus cross-cutting directories:
- **Executive (`executive/`)** — composite leadership dashboards and multi-period revenue crosstabs.
- **Probes (`probes/`)** — focused single-feature Crystal Reports isolations (`P20`–`P28`).

---

## Deliberate data signals

`apps/solstice-seed` shapes every distribution deterministically from seed `0x534F4C5354494345` (`"SOLSTICE"`):

- **Pareto ~80/20 customer revenue** — `STRATEGIC` accounts dominate order volume (Top-10 accounts & `% of Total`).
- **Seasonal Q4 peak** — hardware orders surge in Q4 (Line/Area trends).
- **Mid-year heatwave market spike** — July–August `market_price` OHLC spike ripples into `PEAK_DISPATCH` operating
  charges (Stock/OHLC & Stacked Bar charts).
- **One chronically under-performing contractor** (`contractor_id = 1`, avg ~68% on-time vs. ~95% peers) — clear
  outlier on Radar and Gauge scorecards.
- **Right-skewed restoration durations** (`actual_restore - actual_dispatch`) — realistic long tail for Histograms,
  Scatter, and Bubble charts.
- **Negative credit-memo invoices & over-budget projects** — exercises negative currency formatting `($305.00)` and
  Alert Crimson conditional formatting naturally.

---

## Data tiers

- **`small`** (`telemetry_event` = 10,054 rows) — committed to `tests/solstice/sql/solstice.sql` for fast CI.
- **`large`** (`telemetry_event` ≈ 1M rows) — generated on demand via `solstice-seed --tier large` for performance
  testing.

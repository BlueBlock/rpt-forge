# Solstice report style guide + base-template spec

Shared visual and authoring conventions for the **Solstice Energy & Grid Systems** corpus, plus the build recipe for
the base report (`solstice_template.rpt`) that every report is derived from. Goal: 28 reports that read as **one
cohesive company**.

**How to use:** build `solstice_template.rpt` once from §5, then **File → Save As** into
`tests/solstice/reports/<division>/<name>.rpt` for each report, and add that report's tables/commands and body.

> **Harness caveat:** keep `solstice_template.rpt` under `tests/solstice/template/` — **not** under
> `tests/solstice/reports/` — so the L1 decode net covers it while the L3 PostgreSQL render harness skips it.

---

## 1. Brand color tokens

| Token | Hex | RGB (Crystal) | Use |
| --- | --- | --- | --- |
| Deep Slate | `#1B2A38` | `27, 42, 56` | Report title, company wordmark, Group #1 headers, column-header fill |
| Solar Amber | `#D97706` | `217, 119, 6` | Accent rules, underlines, primary chart highlight, KPI callouts |
| Grid Sage | `#2D6A4F` | `45, 106, 79` | Secondary chart series, favorable variance / on-target SLA status |
| Charcoal | `#222222` | `34, 34, 34` | Body and detail text |
| Muted Slate | `#64748B` | `100, 116, 139` | Page footers, subtitles, axis labels, secondary metadata |
| Light Surface | `#F4F6F8` | `244, 246, 248` | Zebra alternating row fill, group-band shading, KPI card backgrounds |
| White | `#FFFFFF` | `255, 255, 255` | Text on Deep Slate fills, page canvas |
| Alert Crimson | `#B91C1C` | `185, 28, 28` | Negative amounts, overdue balances, over-budget / SLA-breach alerts |

---

## 2. Typography

Body font **Arial** (metrics-stable default across Windows Crystal Reports Designer and `rpt-forge` bundled/fallback
stacks).

| Element | Font | Size | Weight | Color |
| --- | --- | --- | --- | --- |
| Report title (`@ReportTitle`) | Arial | 16 | Bold | Deep Slate (`#1B2A38`) |
| Company wordmark | Arial | 10 | Bold | Deep Slate (`#1B2A38`) |
| Group #1 header | Arial | 11 | Bold | Deep Slate (`#1B2A38`) |
| Group #2–#7 header | Arial | 10 → 9 | Bold | Deep Slate (`#1B2A38`) |
| Column headings | Arial | 8 | Bold | White on Deep Slate fill (or Deep Slate above Solar Amber rule) |
| Body / detail | Arial | 9 | Regular | Charcoal (`#222222`) |
| Subtotals / totals | Arial | 9 | Bold | Charcoal (Deep Slate for grand total) |
| Page footer | Arial | 7 | Regular | Muted Slate (`#64748B`) |

---

## 3. Page geometry (US Letter portrait default)

- **Default page size:** US Letter Portrait = **12240 × 15840 twips** (8.5 × 11.0 in).
- **Margins:** 0.5 in = **720 twips** on all four sides → usable width **10800 twips** (7.50 in), usable height
  **14400 twips** (10.0 in).
- **No Printer mode:** **Required** (*Page Setup → No Printer (optimize for screen display)* checked on every report).
- **Landscape overrides** (`15840 × 12240 twips`, usable width `14400 twips`):
  - **R05** Invoice Aging Crosstab
  - **R07** Grid Operations Manifest
  - **R15** Executive Dashboard
  - **R16** Revenue Crosstab
  - **R17** Capital Build-Out Gantt

---

## 4. Standard field formats

| Kind | Format | Example |
| --- | --- | --- |
| Currency | Field's own symbol, 2 dp, thousands sep, **negatives in `( )`** and Alert Crimson | `$12,480.00`, `($305.00)` |
| Multi-currency amount | Numeric + `currency_code` suffix | `12,480.00 EUR` |
| Date | `MMM dd, yyyy` (unambiguous US style) | `Nov 14, 2023` |
| Timestamp | `MMM dd, yyyy HH:mm` | `Nov 14, 2023 14:37` |
| Integer / count | `#,##0` | `9,932` |
| Decimal / power (MW, kW) | `#,##0.00` (4 dp for FX and OHLC spot prices) | `142.50`, `48.2750` |
| Percent | `#,##0.0%` | `98.4%` |
| Boolean (`is_*`) | `Yes` / `No` via formula (or conditional badge) | `Yes` |

---

## 5. Building `solstice_template.rpt` (step by step)

1. **New → Blank Report** with no database tables attached yet.
2. **Document Summary Info (*File → Summary Info*):**
   - **Author:** `BlueBlock`
   - **Company:** `Solstice Energy & Grid Systems`
   - Leave machine-specific comments/paths blank.
3. **Page Setup:** US Letter, Portrait, margins **0.5 in** all four sides, check **No Printer (optimize for screen
   display)**.
4. **File → Options → Fields:** set default Date, Number, and Currency formats per §4; default font Arial 9 Charcoal.
5. **Report Header (`RHb`)** — height ~1080 twips (0.75 in):
   - **Insert → Picture** → embed `solstice_logo.png` (~0.55 in square, at left margin `x = 0`). Ensure it is
     **embedded**, not linked to a filesystem path.
   - Text object **`SOLSTICE ENERGY & GRID SYSTEMS`** — Deep Slate, Arial 10 Bold — to the right of the logo.
   - Formula object **`@ReportTitle`** (default `"Solstice Report Template"`) — Deep Slate, Arial 16 Bold — directly
     below the wordmark.
   - **Solar Amber accent rule** (`#D97706`, ~20 twips thick) spanning the full usable width (`10800 twips`) along the
     bottom of the band.
6. **Page Header (`PHb`):** clean band reserved for per-report repeating column headings.
7. **Page Footer (`PFb`)** — height ~360 twips (0.25 in), Arial 7 Muted Slate, thin Light Surface/Slate top rule:
   - **Left:** `Solstice Energy & Grid Systems · Synthetic Demo Data`
   - **Center:** `Print Date` special field (`MMM dd, yyyy`)
   - **Right:** `Page N of M` special field
8. **Report Footer (`RFb`):** empty in the template (reports add grand totals).
9. **File → Save Data with Report:** **unchecked**.
10. Save as `tests/solstice/template/solstice_template.rpt`.

---

## 6. Layout & pagination conventions

- **Group headers:** Deep Slate Bold with a thin Solar Amber underline; indent nested levels cleanly; enable *Keep
  Group Together*.
- **Zebra striping:** Light Surface (`#F4F6F8`) fill on alternating detail rows via
  `if Remainder(RecordNumber, 2) = 0 then Color(244, 246, 248) else crNoColor`.
- **Multi-page reports** (R01, R02, R03, R07, R16, R19):
  - Put repeating column headers in **Page Header**; opening charts/KPIs in **Report Header**; grand totals in
    **Report Footer**.
  - Enable **Repeat Group Header On Each Page** on groups that span page breaks (with `"(continued)"` indicator).
  - Add a **"Brought Forward"** subtotal line where appropriate on continued groups (R03).
- **Explicit deterministic sorting:** Every report must define explicit sort/group keys so PostgreSQL query order
  never introduces baseline flakiness.

---

## 7. Naming conventions

| Artifact | Convention | Examples |
| --- | --- | --- |
| Report file | `NN_snake_case.rpt` under division dir | `hardware/02_equipment_catalog.rpt` |
| Formula | `@PascalCase` | `@ReportTitle`, `@AgingBucket`, `@RestoreHours`, `@HighVoltageBadge` |
| Parameter | `?PascalCase` | `?StatementDate`, `?ReportingCurrency`, `?CustomerIds` |
| Running total | `RT` + PascalCase | `RTBalance`, `RTGenerationMwh` |
| Group | Named by dimension | `Region`, `CategoryL1`, `Site`, `Customer` |

---

## 8. Logo assets

- `assets/solstice_logo.svg` — committed editable vector source (Deep Slate rounded badge, Solar Amber solstice sun +
  grid wave motif, `"SOL"` monogram, Sage/Amber accent bar).
- `assets/solstice_logo.png` — 512×512 RGBA rasterized from the SVG for embedding into Crystal Reports Designer:
  ```sh
  rsvg-convert -w 512 -h 512 tests/solstice/template/assets/solstice_logo.svg \
    -o tests/solstice/template/assets/solstice_logo.png
  ```

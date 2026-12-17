# Migrating `.rpt` Estates Off Crystal with Verified Parity

**rpt-forge** is designed as an **exit ramp off `.rpt`**, not a new proprietary lock-in format. Use it to decode binary Crystal Reports losslessly into open artifacts (`.rpt.kdl` + assets, JSON, target-dialect SQL, parsed formulas, and structured MCP tools), migrate into a modern reporting stack you own (HTML/CSS→PDF, Typst, QuestPDF, BI, SQL/code), and verify every migrated report against deterministic ground-truth outputs from the original `.rpt`.

---

## End-to-End Migration Loop

```text
1. Inventory & Convert   .rpt ──(rpt migrate / rpt-mcp)──▶ .rpt.kdl + assets + SQL + migration brief
2. Freeze Oracle         .rpt ──(rpt-render --db/--json)─▶ Ground-truth PDF + CSV/JSON rows
3. Transition Edits      .rpt.kdl ──(edit + rpt-render)──▶ Verified hotfixes while migration is underway
4. Rebuild in Target     HTML/Typst/QuestPDF/BI ─────────▶ New report in mainstream stack
5. Parity Verification   Compare target data rows & rendered pages against Step 2 oracle
```

---

## 1. Extract Lossless Open Artifacts (`rpt migrate`)

Convert a binary `.rpt` (or a directory of reports in CI) into human- and git-diffable **`.rpt.kdl`** plus extracted sidecar assets (embedded logos, pictures, WMF/EMF metafiles):

```sh
# Convert and verify round-trip KDL idempotency + sidecar asset equality
rpt migrate legacy/invoice_aging.rpt -o migrated/invoice_aging.rpt.kdl --json
```

`rpt migrate` writes `migrated/invoice_aging.rpt.kdl` (plus any sibling asset files), immediately re-parses the written file from disk, and asserts byte-identical re-serialization and asset integrity before exiting 0.

You can also extract target-dialect SQL and validate every formula ahead of rewriting business logic:

```sh
# Extract generated SQL + Add Command SQL + stored-procedure calls in your target dialect
# Supported dialects: postgres, mssql, db2, oracle, mysql, sqlite, odbc
rpt sql legacy/invoice_aging.rpt --dialect postgres
rpt sql legacy/erp_ledger.rpt --dialect oracle
rpt sql legacy/iseries_report.rpt --dialect db2

# Validate all Crystal/Basic formulas (reports syntax & type diagnostics)
rpt formulas legacy/invoice_aging.rpt --json

# Export the complete decoded model for scripted portfolio audits
rpt json-dump legacy/invoice_aging.rpt > invoice_aging.model.json
```

---

## 2. Single-Call AI Migration Specs (`rpt-mcp`)

Register `rpt-mcp` with your coding assistant (Claude, Cursor, VS Code, Antigravity, OpenCode, etc.):

```json
{
  "mcpServers": {
    "rpt-forge": {
      "command": "/path/to/rpt-mcp",
      "args": []
    }
  }
}
```

Then ask the assistant to call **`get_migration_brief`** on a `.rpt` or `.rpt.kdl` file (with optional `dialect`: `"postgres"`, `"mssql"`, `"db2"`, `"oracle"`, `"sqlite"`, `"mysql"`, `"odbc"`). In one call, it receives the full recursive specification across the main report and every subreport:

- Tables, joins, stored-procedure calls, Add Command SQL, and generated target-dialect SQL
- Parameters and prompt groups (types, defaults, multi-value/range flags)
- Every Crystal/Basic formula with static validation diagnostics and referenced fields
- Summaries, running totals (reset/evaluate conditions), groups, and sort order
- Complete banded layout inventory, charts, cross-tabs (dimensions + measures), and subreport links

The assistant can also call **`render_report`** (supporting `fontDir` and sandboxed `imageDir`) to render the original `.rpt` or a modified `.rpt.kdl` to PDF/PNG/SVG/CSV/JSON as a live verification oracle during migration.

---

## 3. Safe Transition Edits with `.rpt.kdl`

If a legacy report needs an urgent wording, color, formula, or SQL tweak while you are migrating off Crystal Designer, edit the `.rpt.kdl` file directly in Git and run it through `rpt-render` (no SAP Crystal Designer required):

```sh
# Render .rpt.kdl directly — sibling sidecar assets are hydrated automatically
rpt-render migrated/invoice_aging.rpt.kdl --db -o check.pdf
```

> `.rpt.kdl` is intentionally scoped as an open interchange and transition format mirroring `.rpt` semantics. Once a report is rebuilt in your destination stack, retire both the `.rpt` and `.rpt.kdl`.

---

## 4. Generate a Ground-Truth Verification Oracle

Before retiring a legacy `.rpt`, freeze a deterministic input snapshot (e.g. a seeded test database or exported JSON/CSV fixture) and capture ground-truth outputs from `rpt-forge`:

```sh
# 1. Visual oracle (deterministic bundled fonts, or pinned --font-dir)
rpt-render legacy/invoice_aging.rpt --json fixtures/aging_rows.json -o oracle/aging.pdf

# 2. Programmatic data-row oracle (using rpt-render-csv / rpt-mcp export_data)
# Compare totals, group subtotals, row counts, and formatted values against your new report.
```

Because `rpt-render` runs deterministically on Linux CI with `--json` / `--csv` / `--db` and pinned `--font-dir`, you can diff your migrated report's outputs against the `.rpt` oracle automatically on every pull request until parity is signed off.

---

## 5. Recommended Target Mapping

| Crystal Reports Concept | Modern Target Equivalent |
| --- | --- |
| Tables, joins & record-selection formula | Parameterized SQL view/CTE (start from `rpt sql --dialect …`) |
| `Add Command` / stored procedure | Direct SQL query / RPC in your target app or BI semantic layer |
| `BeforeReading` / `WhileReading` / `WhilePrinting` formulas & running totals | SQL window functions (`SUM() OVER (...)`) or typed application view-model code |
| Grouped bands, `KeepGroupTogether`, `Page N of M` | HTML/CSS `@page` (WeasyPrint / Chromium), Typst, or QuestPDF |
| Cross-tabs (`0x00a1`) & charts | SQL `FILTER`/`PIVOT` + target charting library (SVG/Vega-Lite/ECharts) |
| Subreports | Nested templates / component partials fed by joined or batched queries |

---

← [Running `.rpt` Headless](headless-runtime.md) · [Documentation index](../README.md) →

# rpt-mcp

Pure-Rust [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) server for Crystal Reports (`.rpt`) and open-format `.rpt.kdl` files, backed directly by the `rpt-forge` workspace crates.

- **Zero SAP runtime / zero .NET / zero Node.js:** single static Rust binary, works on Linux, macOS, and Windows.
- **In-process & mtime-cached:** parses each `.rpt` once and reuses the decoded model across faceted tool calls until the file changes on disk.
- **Recursive subreports:** walks nested subreports at arbitrary depth.

## Build

```sh
cargo build --release -p rpt-mcp
```

The binary lands at `target/release/rpt-mcp` (`target/release/rpt-mcp.exe` on Windows).

## MCP Client Configuration

Register `rpt-mcp` as a stdio MCP server in your client configuration:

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

## Tools (19)

### Inspection (read-only, recursive across subreports)

| Tool | Purpose |
| --- | --- |
| `get_report_summary` | Crystal version, summary info, paper/margins, saved-data status, decode coverage, and object/field counts |
| `get_report_structure` | Areas and sections with heights, suppression/pagination flags, object counts by kind, and conditional formula names |
| `list_report_objects` | Objects with twip bounds, text, bound fields, chart/cross-tab/subreport details (`section` / `kind` filters) |
| `get_data_sources` | Tables, connection metadata (server, database, driver, user — never passwords), and join links |
| `get_database_fields` | Table columns (name, type, length, description), optionally filtered by `table` |
| `get_sql` | Generated join `SELECT` (`postgres` / `mssql` / `db2` / `oracle` / `sqlite` / `mysql` / `odbc`), verbatim Add Command SQL, and SQL Expression fields |
| `list_parameters` | Parameter definitions, types, prompt text, flags, prompt groups, and default/current/initial values |
| `list_formulas` | Formula fields, SQL expressions, running totals, summary fields, custom functions, and alerts (`name` filter) |
| `get_selection_formulas` | Record selection, group selection, saved-data filter, and section/object/border/font-color conditional formulas |
| `get_grouping_and_sorting` | Groups (condition field, direction, date period, Top/Bottom N, hierarchical grouping) and record sorts |
| `get_subreports` | Recursive subreport tree with field/parameter link wiring and table/command/parameter summaries |
| `get_saved_data` | Saved-data schema and paginated rows (`offset` / `limit`, up to 500 per call) |
| `get_migration_brief` | Single-call recursive migration specification: tables, joins, generated & command SQL, parameters, validated formulas, conditional-formatting & custom-function bodies, summaries, running totals, groups/sorts, layout inventory, charts, cross-tabs + measures, maps, dynamic picture formulas, subreport links, and explicit `migrationRisks` |
| `search_reports` | Recursive search across all `.rpt` and `.rpt.kdl` files under `dir` (`scope`: `all`, `sql`, `formulas`, `fields`, `text`, `parameters`, `tables`) |

### Formula Checking & Evaluation

| Tool | Purpose |
| --- | --- |
| `check_formulas` | Static syntax + semantic validation of every formula in a report across main and all subreports |
| `eval_formula` | Parse, validate, and evaluate an ad-hoc Crystal or Basic syntax formula with mock field/parameter/formula bindings |

### Export, Render & Hygiene

| Tool | Purpose |
| --- | --- |
| `export_report` | Export the report definition as compact `kdl` (default; writes collision-safe `<stem>.assets/` sidecar pictures when `out` is given) or exhaustive `json` (inline or written to `out`) |
| `render_report` | Render saved data or JSON/CSV/XML fixtures (`jsonPath`/`jsonData`, `csvPath`/`csvData`, `xmlPath`/`xsdPath`, with optional `params`, `locale`, `fontDir`, and `imageDir`) to `pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, or `xlsx` |
| `anonymize_report` | Strip identifying authoring metadata into a new `.rpt` and immediately re-open it to verify roundtrip integrity (binary `.rpt` only; supports `dryRun`) |

## Security & Stewardship

See [SECURITY.md](https://github.com/BlueBlock/rpt-forge/blob/main/SECURITY.md#ownership--supply-chain-stewardship) for vulnerability reporting and my ownership & supply-chain stewardship commitments (not for sale, public notice before maintainer changes, CI-attested releases, and SSH-signed commits/tags).

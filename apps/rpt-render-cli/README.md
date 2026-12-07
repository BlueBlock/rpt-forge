# rpt-render-cli (`rpt-render`)

Headless command-line renderer turning Crystal Reports (`.rpt`) files plus data (saved data, live databases, or
XML/ADO.NET DataSets) into paginated, archival (`--pdfa`), and accessible (`--pdfua`) PDF.

## Build

```sh
# Default build (PostgreSQL + SQLite live-DB drivers, plus saved data & XML/XSD)
cargo build --release -p rpt-render-cli

# Include SQL Server (TDS over rustls)
cargo build --release -p rpt-render-cli --features db-mssql

# Minimal build without live database drivers
cargo build --release -p rpt-render-cli --no-default-features
```

The binary lands at `target/release/rpt-render` (`target/release/rpt-render.exe` on Windows).

## Common Commands

```sh
# Render embedded saved data
rpt-render report.rpt -o out.pdf

# Supply parameters, locale, or checked PDF/A & PDF/UA-1 output
rpt-render report.rpt -p Region=West -p Region=East --locale de-DE -o out.pdf
rpt-render report.rpt --pdfa 2b -o archive.pdf
rpt-render report.rpt --pdfua --lang en-US --title "Report Title" -o accessible.pdf

# Live database (URL read from environment — never a CLI flag)
rpt-render report.rpt --list-sources
RPT_DB_URL='postgres://user:pass@host:5432/db' rpt-render report.rpt --db -o out.pdf

# XML / ADO.NET DataSet with optional standalone XSD
rpt-render report.rpt --xml data.xml --xsd schema.xsd -o out.pdf
```

> `rpt-render` targets PDF only. For **SVG, HTML, CSV, TSV, JSON rows, or Excel (`.xlsx`)** output, use the Rust
> backend crates (`rpt-render-svg`, `rpt-render-csv`, `rpt-render-xlsx`), [`rpt-viewer`](../rpt-viewer/README.md), or
> [`rpt-mcp`](../rpt-mcp/README.md)'s `render_report` tool.

See [`docs/rendering/08-cli.md`](../../docs/rendering/08-cli.md) for the complete flag and contract reference.

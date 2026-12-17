# Running Legacy `.rpt` Portfolios Headless

Run existing SAP Crystal Reports (`.rpt`) files across Linux, macOS, Windows, and minimal containers with **zero SAP Crystal Reports runtime, zero Windows dependency, and zero .NET SDK**.

This guide covers the full operational loop: discovering data sources, supplying live databases or host-pushed JSON/CSV/XML rows, pinning corporate fonts and dynamic image directories in containers, producing archival PDF/A or accessible PDF/UA-1 output, and embedding the pipeline in CI.

---

## 1. Install or Run in Docker

Download a static pre-built archive (`rpt`, `rpt-render`, `rpt-mcp`) from [GitHub Releases](https://github.com/BlueBlock/rpt-forge/releases) — Linux builds are statically linked `musl` binaries (`x86_64` / `aarch64`) that drop cleanly into `scratch`, Alpine, or distroless containers.

Or build the minimal `scratch` container image directly from the repository [`Dockerfile`](../../Dockerfile):

```sh
docker build -t rpt-forge:local .
docker run --rm -v "$PWD/reports:/reports:ro" -v "$PWD/out:/out" \
  rpt-forge:local /reports/invoice.rpt -o /out/invoice.pdf
```

---

## 2. Discover Parameters & Data Sources First

Before executing an unfamiliar `.rpt` in production or CI, inspect its inputs, SQL, and connection slots with no database required:

```sh
# 1. Inspect parameters, prompt groups, and types
rpt inputs report.rpt

# 2. Check every formula for syntax/semantic errors before runtime
rpt formulas report.rpt

# 3. Discover every database connection and the exact env var rpt-render expects
rpt-render report.rpt --list-sources
```

`--list-sources` prints each distinct server slot (including linked and unlinked subreports) and the exact environment variable (`RPT_DB_URL` or `RPT_DB_URL_<SERVER>`) required for `--db`.

---

## 3. Choose Your Data Source

### A. Embedded Saved Data (Archival / Zero-DB)

Reports saved with data render out of the box with no external dependencies:

```sh
rpt-render archive_q4.rpt -o archive_q4.pdf
```

### B. Live Databases (`--db`)

Connection strings are read **exclusively from environment variables** (`RPT_DB_URL` / `DATABASE_URL` or per-server `RPT_DB_URL_<SERVER>`), never CLI flags, so credentials never appear in `ps` output or shell history.

```sh
# PostgreSQL (TLS via rustls + OS trust store)
RPT_DB_URL='postgres://rpt_ro:secret@db.internal:5432/billing?sslmode=require' \
  rpt-render statement.rpt --db \
  -p StatementDate=2026-03-31 \
  -p Region=North -p Region=West \
  -o statement.pdf -v

# SQL Server / MSSQL (requires `--features db-mssql`)
RPT_DB_URL='mssql://rpt_ro:secret@sql.internal:1433/ERP' \
  rpt-render ledger.rpt --db -o ledger.pdf

# SQLite
RPT_DB_URL='sqlite:///var/data/warehouse.db' \
  rpt-render inventory.rpt --db -o inventory.pdf
```

Add `--selection '{Invoice.Status} <> "Void"'` to AND an extra Crystal-syntax filter into the pushed SQL `WHERE` clause (with any non-pushable part evaluated per row in-engine).

### C. Host-Pushed JSON, CSV, or XML (No Direct DB Access Needed)

When your application, microservice, or ETL job already owns the query (including Oracle, IBM DB2, REST APIs, or row-level security gateways), push rows directly via `--json`, `--csv`, or `--xml`:

```sh
# Multi-table JSON payload (resolved against QESession tables, joins, and subreports)
my-service export-report-data --id 42 | rpt-render invoice.rpt --json - -o invoice.pdf

# Flat CSV / TSV rows piped on stdin
psql -c "\copy (SELECT * FROM v_aging) TO STDOUT CSV HEADER" \
  | rpt-render aging.rpt --csv - -o aging.pdf

# ADO.NET DataSet XML with optional standalone XSD schema
rpt-render order_ack.rpt --xml dataset.xml --xsd dataset.xsd -o order_ack.pdf
```

---

## 4. Reproducible Fonts & Dynamic Images in Linux / Docker

### Pinned Fonts (`--font-dir`)

By default, `rpt-render` uses its bundled Liberation + DejaVu faces so layout and pagination are identical on every machine. When your reports rely on corporate or Microsoft-metric fonts in Linux/Docker CI, mount a pinned font directory instead of relying on unpredictable host fonts:

```sh
rpt-render report.rpt --db \
  --font-dir /opt/corp-fonts \
  --locale en-US \
  -o report.pdf
```

Run `rpt-render --list-fonts -v --font-dir /opt/corp-fonts` to verify exactly which `.ttf`/`.otf` faces were loaded.

### Sandboxed Dynamic Pictures (`--image-dir`)

Crystal reports using `PictureObject.location_formula` (e.g., `"C:\Images\" + {Product.Sku} + ".png"`) do **not** read the host filesystem by default. Opt in with `--image-dir <dir>`, which enforces canonicalized root confinement (blocking `..` traversal) and automatically falls back to basename lookup so legacy Windows paths resolve cleanly on Linux containers:

```sh
rpt-render catalog.rpt --db \
  --image-dir /srv/assets/product-photos \
  -o catalog.pdf
```

---

## 5. Archival PDF/A & Accessible PDF/UA-1 Output

`rpt-render` validates PDF/A and PDF/UA-1 conformance before writing output:

```sh
# Archival PDF/A-2b (also supports 1b, 3b, 1a, 2a, 3a)
rpt-render statement.rpt --db --pdfa 2b -o statement_archive.pdf

# Accessible PDF/UA-1 with document language and chart alt-text
rpt-render dashboard.rpt --db --pdfua --lang en-US \
  --alt 'Chart1=Quarterly revenue by region' \
  -o dashboard_accessible.pdf
```

---

## 6. Embedding in Rust Applications

For high-throughput services or multi-format output (PDF, SVG, HTML, XLSX, CSV/TSV/JSON), use [`rpt-render`](../rendering/10-examples.md) directly — `ReportDocument::load` accepts both `.rpt` and `.rpt.kdl`:

```rust
use rpt_render::{Locale, RenderOptions, RenderSource, ReportDocument};

let doc = ReportDocument::load("statement.rpt")?;
let pages = doc.render_with(RenderOptions {
    datasource: RenderSource::Saved,
    locale: Locale::from_tag("en-US"),
    ..RenderOptions::default()
});
let pdf_bytes = rpt_render::render_backend(&pages, &rpt_render::PdfBackend, &Default::default());
```

See [Render examples](../rendering/10-examples.md) for custom `RowSource` adapters, `ImageResolver`, `UflRegistry`, and WebAssembly builds.

---

← [Workflow guides](README.md) · [Migrating Off `.rpt`](migrating-off-rpt.md) →

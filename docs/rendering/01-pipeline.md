# The pipeline

The rendering layer turns a decoded [report model](../reader/01-semantic-model.md) plus a data source into paginated,
rendered output across six output targets (PDF, SVG/HTML, XLSX, CSV/TSV/JSON, and native Windows GDI printing). It is
built on the reader; the core pipeline and portable file/export backends are pure, WASM-safe Rust, while native
database drivers and Windows-native crates sit behind traits (`RowSource`, `TextLayout`, `PageBackend`) so the portable
core never depends on them.

```mermaid
flowchart TD
    RPT[".rpt file"] -->|" rpt-reader (decode) "| MODEL["Report model<br/>(rpt-model)"]
    SRC["data source<br/>(saved data · live DB · XML/JSON/CSV)"] --> DATA
    MODEL --> DATA["rpt-data<br/>RowSource → selection → sort → grouping → summaries"]
    DATA --> DS["Dataset"]
    DS --> LAYOUT["rpt-layout<br/>place objects · paginate · resolve values + formats"]
    LAYOUT --> IR["PagedDocument<br/>the backend-agnostic Page IR (rpt-pages)"]
    IR --> PDF["rpt-render-pdf → PDF / PDF/A / PDF/UA"]
    IR --> SVG["rpt-render-svg → SVG / HTML"]
    IR --> XLSX["rpt-render-xlsx → Excel (.xlsx)"]
    IR --> CSV["rpt-render-csv → CSV / TSV / JSON"]
    IR --> WIN["rpt-render-winprint → Win32 GDI print & viewer"]
```

Each stage is a crate with one job (see [the codebase](../project/codebase.md) for the full 32-member table):

| Stage | Crate | Role |
|---|---|---|
| **Model** | `rpt-model` | The format-neutral semantic model the whole pipeline consumes. Every crate below depends on **this**, never on `rpt-reader`, so the render stack links no decoder — no CFB, no inflate. Only the `rpt-render` facade links one, for `ReportDocument::load`. |
| | `rpt-formula` | The formula engine (Crystal & Basic syntax, 3-pass VM, UFL registry), depended on directly by every stage that evaluates formulas (`rpt-data`, `rpt-layout`, `rpt-query`). |
| **Data** | `rpt-data` | A `RowSource` feeds rows through record selection → sort → grouping → summaries into a `Dataset`. Carries the formula-evaluation context (`Global`/`Shared` variables, per-record cache). |
| | `rpt-query` / `rpt-db-postgres` / `rpt-db-sqlite` / `rpt-db-mssql` / `rpt-db-odbc` | The live-DB path: `rpt-query` builds the joined `SELECT` over only the tables/columns the report references (unused tables are pruned rather than cross-joined) and pushes the translatable record-selection subset into `WHERE`; the native `rpt-db-*` crates execute it as a `RowSource`. |
| | `rpt-db-xml` / `rpt-db-json` | Pure-Rust, WASM-portable file `RowSource` adapters for XML / ADO.NET DataSets (with optional XSD schema typing) and JSON / CSV datasets. |
| **Layout** | `rpt-layout` | Walks the report's areas/sections over the `Dataset`, resolves each object's value + display format, places it at its twip position, and paginates band-by-band. Text metrics come from an injected `TextLayout`. |
| | `rpt-format-value` | Value → string (number / currency / date / time / bool), driven by a `Locale` merged with the field's stored format. |
| | `rpt-text` / `rpt-text-directwrite` | The text stack: `rpt-text` (cosmic-text) provides portable font metrics + Unicode/CJK line-breaking behind `TextLayout`; `rpt-text-directwrite` offers an optional native Windows DirectWrite `TextLayout`. |
| | `metafile` | The standalone Windows-metafile (**EMF**, embedded **EMF+** / GDI+, and **WMF**) parser `rpt-layout` replays vector pictures through: it resolves coordinate machinery and emits device-independent shapes via `MetafileSink`. Dependency-free and WASM-safe. |
| **IR** | `rpt-pages` | The `PagedDocument` / `Page` / `DrawOp` intermediate representation and `PageBackend` trait every output backend consumes. |
| **Backends** | `rpt-render-pdf` | Serializes the Page IR to PDF via `krilla` with font-subset embedding, tagged structure trees, and checked PDF/A and PDF/UA-1 conformance. |
| | `rpt-render-svg` | Serializes the Page IR to per-page SVG (`SvgBackend`) or self-contained HTML previews (`HtmlBackend`). WASM-safe. |
| | `rpt-render-xlsx` | Serializes the Page IR to Office Open XML Excel (`.xlsx`) workbooks (`XlsxBackend`). Zero-new-dependency and WASM-safe. |
| | `rpt-render-csv` | Extracts structured rows from the Page IR into CSV/TSV (`CsvBackend`) or JSON (`JsonBackend`). WASM-safe. |
| | `rpt-render-winprint` | Native Windows Win32 GDI printing `PageBackend` (`WinPrintBackend`) and offscreen HDC renderer used by `rpt-viewer`. |
| | `rpt-render-util` | Shared backend-serialization helpers (twip→point conversion, text-placement math, image content hashing, BMP decoding) — kept out of the frozen Page IR (WASM-safe, depends only on `rpt-pages`). |
| **Facade** | `rpt-render` | Ties it together (`ReportDocument`, free functions). A library crate. |
| **Apps** | `rpt-render-cli` / `rpt-viewer` / `rpt-mcp` (`apps/`) | Headless PDF CLI (`rpt-render`), native Windows desktop viewer (`rpt-viewer`), and stdio MCP server (`rpt-mcp`). |

## WASM targets

The core pipeline and portable backends are WASM-safe: **`rpt-render-pdf`** (krilla + fontdb), **`rpt-render-svg`**,
**`rpt-render-csv`**, **`rpt-render-xlsx`**, **`rpt-db-xml`**, and **`rpt-db-json`** compile for
`wasm32-unknown-unknown` unmodified. The *host font scan* is the one thing a WASM host does not get — and it is no
longer something such a host has to work around, because the **bundled faces are the default on both halves of the font
stack** (`RenderOptions::fonts` and `PdfOptions::fonts` both default to `FontSource::Bundled`), so nothing scans a
filesystem unless a caller asks for `FontSource::System`. A host that needs real report fonts either injects them into a
`CosmicLayout` (`load_font_bytes`) or stops at the Page IR and draws it itself. `rpt-render` has no features, so there
is no build knob to get wrong: the font-accurate stack is always compiled, and a host that wants to supply its own faces
injects a font-loaded `CosmicLayout` via `render_dataset_with`. Native DB drivers and Windows-native crates live behind
traits (`RowSource`, `TextLayout`, `PageBackend`) and are never linked by `rpt-render`. The `wasm` CI job compiles the
13 core WASM-safe crates for `wasm32-unknown-unknown` on every push, so an accidental native-dep leak fails CI.

---

[Index](README.md) · **Next:** [Driving a render (library API)](02-api.md) →

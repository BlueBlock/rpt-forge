//! `rpt-render` — the unified command-line renderer for Crystal Reports (`.rpt`) and `.rpt.kdl`.
//!
//! One entrypoint for the five inputs a render needs — the report (binary `.rpt` or open
//! `.rpt.kdl`), a datasource (embedded saved data, a live database via `--db`, or local
//! `--xml`/`--json`/`--csv` files), a locale, report parameters, and an output destination (file
//! or stdout) — with NORMAL/VERBOSE logging and a pre-fetch DB healthcheck.
//! Companion to the `rpt` inspection/export CLI.
//!
//! This module doc is the authoritative usage contract; the [`USAGE`] string mirrors it for `--help`,
//! and the per-module docs ([`datasource`], [`params`], [`locale`]) document the internals.
//!
//! ## Invocation
//! ```text
//! rpt-render <file.rpt | file.rpt.kdl> [OPTIONS]
//! ```
//!
//! ## Flags
//! - `--saved` / `--db` / `--xml <path>` / `--json <path>` / `--csv <path>` (mutually exclusive) —
//!   datasource selection; default (none) is the report's saved data if present, else empty (only
//!   static bands render).
//! - `--xml-table <name>` — select a specific table from the `--xml` dataset (optional; overrides
//!   `QESession` table/join resolution).
//! - `--xsd <path>` — optional standalone XSD schema file augmenting/overriding `--xml` column types.
//! - `--json-table <name>` — select a specific table from a multi-table `--json` dataset (optional;
//!   overrides `QESession` table/join resolution).
//! - `--csv-delimiter <char|tab>` — field delimiter for `--csv` (default `,`; accepts `tab`/`\t`,
//!   `comma`, `semicolon`, `pipe`, or a single ASCII byte).
//! - `--list-fonts` — print the font library a render would use (face count, origins, searched
//!   directories, generic mappings) and exit; needs no report. `-v` lists every face with its path.
//! - `--list-sources` — print the report's live data sources and the exact env var to set for each,
//!   then exit without rendering.
//! - `--selection <formula>` — AND a Crystal-syntax record-selection formula onto the report's own.
//! - `-p`, `--param Name=Value` — a report parameter; repeatable, and repeating one name builds a
//!   multi-value parameter. Values are coerced to the declared type (see [`params`]).
//! - `--locale <tag>` — locale for date/number formatting (e.g. `en-US`, `de-DE`).
//! - `--paper <size>` — override default paper size (`a3`..`a5`, `b4`, `b5`, `letter`, `legal`,
//!   `tabloid`, `ledger`, `executive`, `statement`, `folio`).
//! - `--system-fonts` — measure and embed the host's installed faces instead of the bundled ones (see
//!   [Fonts](#fonts)).
//! - `--font-dir <dir>` — lay out and embed `.ttf`/`.otf` faces from `<dir>` with bundled fallback
//!   and no host OS font scan (reproducible corporate-font rendering in Docker/CI).
//! - `--font-map <Legacy=Substitute>` — repeatable case-insensitive font family alias (e.g.
//!   `--font-map Calibri=Carlito`), applied consistently to layout measurement, PDF embedding, and
//!   emitted SVG/HTML/XLSX font names.
//! - `--image-dir <dir>` — opt-in sandboxed directory for resolving dynamic `PictureObject` location
//!   formulas (with basename fallback for legacy Windows paths).
//! - `--crystal-font-scale` — scale non-chart text by Crystal SP40's `ForceLargerFonts=0` cell-height
//!   factor (`units_per_em / (ascender - descender)`).
//! - `--pdfa <1b|2b|3b|1a|2a|3a>` — export against a PDF/A archival standard (see
//!   [Archival](#archival-pdfa)); the `a` levels additionally require tagging.
//! - `--pdfua` — export against PDF/UA-1, the accessibility standard (see [Tagging](#tagging)).
//! - `--tagged` — emit a structure tree without claiming any standard.
//! - `--lang <tag>` — the document's natural language (`en-US`); no report stores one.
//! - `--title <text>` — the document's title, overriding the report's own summary title.
//! - `--alt <Object>=<text>` — alternate text for a picture or chart; repeatable, and an empty text
//!   marks the graphic decorative.
//! - `-f`, `--format <fmt>` — output format: `pdf` (default), `svg`, `html`, `csv`, `tsv`,
//!   `json-rows`, or `xlsx`. When omitted, inferred from `-o`'s extension (`.svg`, `.html`,
//!   `.csv`, `.tsv`, `.json`, `.xlsx`, `.pdf`), defaulting to `pdf`.
//! - `--page <N>` — 1-based page number for `svg` output (single-page SVG to `-o` or stdout).
//! - `--pages <range>` — 1-based page list/range (e.g. `1-5`, `1,3,7-`) applied across PDF, SVG,
//!   HTML, CSV, TSV, JSON-rows, and XLSX output. Mutually exclusive with `--page`.
//! - `--burst-group1` — split a grouped report into one output file per Group-1 instance inside
//!   the directory passed to `-o <dir>` (e.g. `001-ACME.pdf`, `002-Solstice.pdf`).
//! - `--data-only` — for `xlsx`, emit raw unstyled data cells instead of formatted cells.
//! - `--ufl-pack <common>` — opt-in pure-Rust UFL shim pack (`UflCode39`/`BarcodeC39`,
//!   `UflCode128`/`BarcodeC128`, `SpellNumber`/`UflSpellNumber`, `UflFormatPhone`, `UflSlugify`).
//! - `--worker` — persistent JSON-lines batch worker mode (reads one JSON request per stdin line,
//!   writes one JSON response per stdout line, reusing loaded fonts and decoded templates across
//!   jobs; needs no positional `<file.rpt>`).
//! - `-o`, `--output <path>` — output file (or directory for multi-page `svg`; `-` or omitted = stdout).
//! - `-v`/`--verbose`, `-q`/`--quiet` (mutually exclusive), `-h`/`--help`, `-V`/`--version`.
//!
//! ## Datasource (`--db`) URL schemes
//! `--db` takes the connection URL(s) from the environment (never the command line, so no password
//! leaks into `ps`/history). The URL scheme selects the backend:
//!
//! - `postgres://` (or `postgresql://`) — implemented.
//! - `sqlite:///path/to/file.db` (or `sqlite::memory:`) — implemented.
//! - `mssql://user:password@host:port/dbname` (or `sqlserver://`) — implemented behind the opt-in `db-mssql`
//!   feature; `?encrypt=` and `?trust_cert=` options are documented in the `rpt-db-mssql` crate.
//! - `mysql://`, `mariadb://` — recognized but not yet implemented.
//!
//! A single-server report reads `RPT_DB_URL`, falling back to `DATABASE_URL`. A report that spans
//! multiple servers (via subreports) needs one URL per distinct server in `RPT_DB_URL_<SERVER>`,
//! where `<SERVER>` is the server name upper-cased with non-alphanumerics turned to `_`. Run
//! `--list-sources` to print the exact variable names for a report. (See [`datasource`].)
//!
//! ## Locale resolution
//! Precedence: an explicit `--locale` overrides the host OS locale (`LC_ALL`/`LC_NUMERIC`/`LANG`),
//! which overrides the `en-US` fallback. (See [`locale`].)
//!
//! ## Fonts
//! By default both halves of the font stack — the metrics layout measures with and the faces the PDF
//! embeds — come from the **bundled** Liberation/DejaVu set, so the same report and rows render to the
//! same bytes on every machine. `--system-fonts` switches both halves to the host's installed library,
//! which is what you want when the report's real faces are installed and fidelity matters more than
//! reproducibility. Only Arial, Times New Roman and Courier New are metric-compatible with the bundled
//! set, so for any other family the two modes lay text out differently.
//!
//! ## Archival (PDF/A)
//! `--pdfa 1b|2b|3b` exports against the corresponding ISO 19005 level-B standard. It is a **checked
//! claim**: the render fails, naming every unmet requirement, rather than writing a file that claims
//! conformance it does not honour — so a `--pdfa` run either produces a conforming document or produces
//! nothing and exits non-zero. `--pdfa 1a|2a|3a` adds the level-A accessibility requirements, which is
//! the same claim plus the tagging one below.
//!
//! The levels are not "newer is better". `1b` is PDF 1.4 and forbids transparency and 16-bit images
//! outright, so a report that legally uses either fails `--pdfa 1b` and passes `--pdfa 2b` — that is
//! the standards differing, not a defect. Conforming output also differs from ordinary output by
//! design: rasters embed uninterpolated (PDF/A forbids `/Interpolate true`), and the document carries
//! an output intent, XMP metadata and a creation date. The date is the Unix epoch, not the host clock,
//! so the same report still renders to the same bytes on every machine and every run.
//!
//! ## Tagging
//! `--tagged` adds a **structure tree** — what each mark means and in what order it is read — and
//! claims nothing. `--pdfua` (ISO 14289-1) and `--pdfa 1a|2a|3a` are the standards that require one,
//! and they are checked claims like the archival levels.
//!
//! A conforming tree needs three things a `.rpt` does not fully carry, so the render is **refused**,
//! naming each, rather than granting an accessibility claim it cannot support:
//!
//! - the document's **natural language** (`--lang en-US`) — no report stores one, and the render
//!   locale states number and date conventions rather than language;
//! - a **title** (PDF/UA-1 only) — taken from the report's summary information when the author filled
//!   it in, overridable with `--title`;
//! - **alternate text** for every picture and chart (`--alt <Object>=<text>`) — taken from the
//!   object's stored `ToolTipText` when it has one. `--alt <Object>=` with an empty text is the HTML
//!   `alt=""` convention: the graphic is decorative and is emitted as an artifact. The refusal names
//!   each undescribed figure, so a first run tells you exactly which `--alt` flags to add.
//!
//! ## Output
//! Supports `pdf` (default), `svg`, `html`, `csv`, `tsv`, `json-rows`, and `xlsx` via `-f`/`--format`
//! (or inferred from `-o`'s file extension). `-o` names an output file (or a directory for multi-page
//! `svg`), while `-` or omitting `-o` writes to stdout (binary `pdf`/`xlsx` refuse interactive
//! terminals). A `.png` path is refused because raster PNG output is not emitted.

// `db` is an umbrella over the driver-agnostic live-DB machinery, turned on BY each driver feature
// and never selectable alone: without a driver every `--db` render resolves its connections and then
// fails with "not available in this build", so the whole path is reachable only through a driver.
// Rejecting the combination at compile time is what lets the code gate that machinery on plain
// `feature = "db"` — under any buildable configuration it implies at least one driver.
#[cfg(all(
    feature = "db",
    not(any(feature = "db-postgres", feature = "db-sqlite", feature = "db-mssql"))
))]
compile_error!(
    "the `db` feature is the shared live-DB machinery, not a build on its own: enable a driver \
     (`db-postgres`, `db-sqlite` and/or `db-mssql`), which turns `db` on, or none of them for a DB-free build"
);

mod applog;
mod datasource;
mod error;
mod locale;
mod output;
mod params;
mod worker;

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use rpt_data::{EmptySource, RowSource, SavedDataSource};

use error::RenderError;

use applog::{Comp, Level, Log};

/// The `-V`/`--version` line. The version comes from `[workspace.package] version` in the root
/// manifest, which every crate inherits and Cargo exposes to the build as `CARGO_PKG_VERSION`, so
/// the binary reports the version it was compiled from and nothing has to be kept in step by hand.
const VERSION: &str = concat!("rpt-render ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = concat!(
    "rpt-render ",
    env!("CARGO_PKG_VERSION"),
    " — render a Crystal Reports (.rpt) or .rpt.kdl file to PDF, SVG, HTML, CSV, TSV, JSON rows, or XLSX

Opens the report, runs the data pipeline + layout engine, and writes the paginated result through
the chosen backend. Rows come from the report's embedded saved data (default) or a live database
(--db); text is laid out and embedded from the bundled faces, so the output is the same on every
machine (--system-fonts uses the host's installed faces; --font-dir loads a pinned font directory).

USAGE:
    rpt-render <file.rpt | file.rpt.kdl> [OPTIONS]

ARGS:
    <file.rpt | file.rpt.kdl>   the report to render (binary .rpt or open .rpt.kdl)

DATASOURCE (default: the report's saved data if present, else empty):
        --saved            use the report's embedded saved data
        --db               fetch rows live (main report + subreports) from the database URL(s) in
                           the environment (see DATABASE CONFIGURATION). The URL scheme selects the
                           backend.
        --xml <path>       load rows (main report + subreports) from an XML / ADO.NET DataSet file,
                           resolving tables and joins from QESession when declared.
        --xml-table <name> select a single table from --xml by name instead of QESession join/table
                           resolution.
        --xsd <path>       apply a standalone .xsd schema to --xml (augments/overrides embedded
                           <xs:schema>).
        --json <path>      load rows (main report + subreports) from a JSON file ('-' reads stdin)
                           containing either a top-level array of row objects or a multi-table
                           object {\"Table\": [{...}, ...]}, resolving tables and joins from
                           QESession when declared.
        --json-table <name>
                           select a single table from --json by name instead of QESession
                           join/table resolution.
        --csv <path>       load rows from an RFC 4180 CSV/TSV file ('-' reads stdin), binding to
                           the report's primary table alias and declared column types.
        --csv-delimiter <char|tab>
                           field delimiter for --csv (default ','; accepts 'tab'/'\\t', 'comma',
                           'semicolon', 'pipe', or any single ASCII character).
        --list-sources     print the report's live data sources and the exact env var to set for
                           each, then exit (no render). Use this to discover what `--db` needs.
        --list-fonts       print the font library a render would use — how many faces, where they
                           came from, which directories were searched, and what the sans-serif /
                           serif / monospace generics resolve to — then exit. Needs no <file.rpt>.
                           Add -v for a line per face with its path; add --system-fonts to list the
                           host's library instead of the bundled one.

SELECTION:
        --selection <formula>  narrow the records the report shows with a Crystal-syntax record-selection
                           formula, e.g. --selection '{Orders.Year} = 2024 and {Orders.Qty} <> 0'. It is
                           ANDed with the selection the report stores, if any. With --db, the part that
                           translates to SQL is pushed into the WHERE; the rest is applied per row.

PARAMETERS:
    -p, --param Name=Value report parameter (see `rpt inputs <file>`). Repeatable; repeat the same
                           name for a multi-value parameter. Values are coerced to the declared type.

LOCALE:
        --locale <tag>     locale for date/number formatting (e.g. en-US, de-DE). Default: the host
                           locale (LC_ALL/LC_NUMERIC/LANG), else en-US.

PAPER:
        --paper <size>     print on this paper instead of what the report stores: a3, a4, a5, b4, b5,
                           letter, legal, tabloid, ledger, executive, statement or folio (portrait; a
                           landscape report keeps its orientation). A report that stores no paper
                           (the printer's default) uses US Letter under a North American locale
                           (en-US, en-CA, es-MX …) and A4 under any other.

FONTS (default: the bundled Liberation/DejaVu faces, so the render is reproducible on any machine):
        --system-fonts     lay out and embed the host's installed faces instead. Use it when the
                           report's real fonts are installed and fidelity matters more than
                           reproducibility; the output then depends on this machine's font library.
        --font-dir <dir>   lay out and embed `.ttf`/`.otf` faces from <dir> (plus the bundled
                           fallback, with no OS scan). Ideal for mounting licensed corporate fonts
                           into Docker or Linux CI containers reproducibly.
        --font-map <A=B>   map legacy font family <A> to substitute <B> (case-insensitive,
                           repeatable, e.g. --font-map Calibri=Carlito). Applied to layout
                           metrics, PDF embedding, and SVG/HTML/XLSX font names.
        --image-dir <dir>  opt-in directory for resolving dynamic PictureObject location formulas
                           (sandboxed to <dir>; falls back to basename lookup so legacy Windows
                           paths like 'C:\\Images\\sku.png' resolve cleanly on Linux/Docker).
        --crystal-font-scale
                           scale non-chart/image text glyphs by Crystal SP40's `ForceLargerFonts=0`
                           cell-height factor (`upem / (ascender - descender)`).

ARCHIVAL (default: an ordinary PDF with no conformance claim):
        --pdfa <LEVEL>     export against the PDF/A standard of that part+level (ISO 19005-1/-2/-3).
                           The claim is CHECKED: if the document does not meet the level the render
                           fails, listing every unmet requirement, and writes nothing — a file
                           claiming conformance it does not honour is worse than no file.

                           The levels differ in what they FORBID, so newer is not simply better:
                             1b   PDF 1.4 — no transparency, no 16-bit images. Most portable, most
                                  restrictive; a report using either legitimately will fail here.
                             2b   PDF 1.7 — transparency and JPEG2000 allowed. The usual choice.
                             3b   as 2b, plus arbitrary file attachments (which this renderer never
                                  emits); pick it only if your archive mandates the -3 family.
                             1a / 2a / 3a
                                  the same, plus the level-A accessibility requirements — a tagged
                                  structure tree and the semantics under ACCESSIBILITY below.

                           So `--pdfa 1b` failing on a report that `--pdfa 2b` renders is the standards
                           differing, not a bug.

                           Conforming output differs from ordinary output by design — rasters embed
                           uninterpolated (PDF/A forbids interpolation), and the file carries an output
                           intent, XMP metadata and a creation date. That date is the Unix epoch rather
                           than the host clock, so the render stays byte-reproducible.

ACCESSIBILITY (default: no structure tree):
        --tagged           emit a structure tree — what each mark means and in what order it is read —
                           without claiming any standard. Makes the report readable by assistive
                           technology and copy-pasteable in reading order.
        --pdfua            export against PDF/UA-1 (ISO 14289-1), the accessibility standard. A
                           CHECKED claim, like --pdfa, and it implies --tagged.

                           A conforming tree needs three things the .rpt does not fully carry, so the
                           render is REFUSED — naming each — rather than claiming an accessibility it
                           cannot deliver:
        --lang <tag>       the document's natural language, e.g. en-US. REQUIRED by --pdfua and
                           --pdfa 1a|2a|3a: no report stores one, and --locale states number/date
                           conventions rather than language, so it cannot stand in.
        --title <text>     the document's title. PDF/UA-1 requires one and makes the viewer show it.
                           Defaults to the report's own summary title when the author filled it in
                           (many leave it empty); this flag overrides it.
        --alt <Obj>=<text> alternate text describing the picture or chart named <Obj>. Repeatable.
                           Defaults to the object's stored ToolTipText when it has one. An EMPTY text
                           (--alt Picture1=) is the HTML alt=\"\" convention: the graphic carries no
                           information and is emitted as an artifact instead of a figure.
                           The refusal names every undescribed figure, so one failed run tells you
                           exactly which flags to add.

OUTPUT:
    -f, --format <fmt>     output format: pdf (default), svg, html, csv, tsv, json-rows, or xlsx.
                           When omitted, inferred from -o's extension (.pdf, .svg, .html, .csv,
                           .tsv, .json, .xlsx), defaulting to pdf.
        --page <N>         1-based page number to emit when rendering SVG (writes one page to
                           -o <file.svg> or stdout). For multi-page SVG without --page, pass a
                           directory path to -o (writes page-001.svg, page-002.svg, ...).
        --pages <range>    1-based page slice (e.g. 1-5, 1,3,7-, -4) applied before writing output.
                           Mutually exclusive with --page.
        --burst-group1     split a grouped report into one file per Group-1 instance inside the
                           directory passed to -o <dir> (e.g. 001-ACME.pdf, 002-Solstice.pdf).
        --ufl-pack <pack>  opt-in pure-Rust legacy UFL shim pack (`common`: SpellNumber,
                           UflCode39/BarcodeC39, UflCode128/BarcodeC128, UflFormatPhone, UflSlugify).
        --worker           persistent JSON-lines batch worker mode: loads fonts once, reads one
                           JSON render request per stdin line, writes one JSON response per stdout
                           line (no positional <file.rpt> required).
        --data-only        for XLSX, emit raw unstyled data cells instead of formatted cells.
    -o, --output <path>    output file (or directory for multi-page SVG); '-' or omitted writes to
                           stdout (binary PDF/XLSX refuse interactive terminals). Always overwrites.

LOGGING:
    -v, --verbose          verbose: also log the SQL sent, timings, and push-down decisions
    -q, --quiet            quiet: errors only
    -h, --help             show this help and exit
    -V, --version          show the version and exit

EXAMPLES:
    # Render the report's saved data to a PDF, CSV, JSON rows, or Excel workbook
    rpt-render report.rpt -o out.pdf
    rpt-render report.rpt --format csv > oracle_rows.csv
    rpt-render report.rpt --format json-rows -o oracle_rows.json
    rpt-render report.rpt --format xlsx --data-only -o workbook.xlsx
    rpt-render report.rpt --format svg --page 1 -o page1.svg

    # Pass parameters (repeat a name for a multi-value parameter); pipe the PDF to stdout
    rpt-render report.rpt -p AsOfDate=2026-01-31 -p Region=West -p Region=East > out.pdf

    # Render from a live database with -v to see the SQL sent and timings
    RPT_DB_URL='postgres://rpt:secret@db.internal:5432/sales' \\
        rpt-render report.rpt --db -o out.pdf -v

    # Push JSON or CSV rows directly from a host app (use '-' to read from stdin)
    rpt-render invoice.rpt --json payload.json -o invoice.pdf
    myapp export-rows | rpt-render invoice.rpt --json - -o invoice.pdf
    rpt-render report.rpt --csv rows.tsv --csv-delimiter tab -o out.pdf

    # Use the host's installed faces (this machine's Arial, Calibri, …) instead of the bundled ones
    rpt-render report.rpt --system-fonts -o out.pdf

    # Export an archival PDF/A-2b; a document that does not meet the level fails instead of writing
    rpt-render report.rpt --pdfa 2b -o archive.pdf

    # Export an accessible PDF/UA-1; the language is not in the report, so it has to be stated
    rpt-render report.rpt --pdfua --lang en-US -o accessible.pdf

    # ...and a report with a chart needs that chart described (an empty text = decorative)
    rpt-render report.rpt --pdfua --lang en-US --alt 'Chart1=Sales by region, 2019-2024' -o out.pdf

DATABASE CONFIGURATION (--db):
    The connection is a single URL taken from the environment — RPT_DB_URL (or DATABASE_URL). It is
    read from the environment, never the command line, so the password is not visible in `ps` or
    shell history; securing the environment itself is up to you. The URL SCHEME selects the backend:

        postgres://user:password@host:port/dbname     (or postgresql://)   [implemented]
        mysql://user:password@host:port/dbname                             [not yet]
        mariadb://user:password@host:port/dbname                           [not yet]
        sqlite:///path/to/file.db  (or sqlite::memory:)                    [implemented]
        mssql://user:password@host:port/dbname        (or sqlserver://)    [implemented, --features db-mssql]

    Examples (RPT_DB_URL takes precedence; DATABASE_URL is the fallback — use either):

        # inline for one run
        RPT_DB_URL='postgres://rpt:secret@db.internal:5432/sales' \\
            rpt-render report.rpt --db -o out.pdf

        # exported once (e.g. the 12-factor DATABASE_URL), reused across commands
        export DATABASE_URL='postgres://rpt:secret@db.internal:5432/sales'
        rpt-render report.rpt --db -o out.pdf

    postgres uses TLS per the URL's ?sslmode= (disable | prefer, the default | require); when TLS is used the server
    certificate is always verified against the OS trust store. Use ?sslmode=require for any remote server.

    postgres, sqlite and mssql are implemented (mssql needs a build with --features db-mssql); mysql
    and mariadb are recognized (the scheme is understood) but not yet implemented.

    MULTIPLE CONNECTIONS:
        A report (with its subreports) can read from more than one server. Each distinct SERVER gets
        its own variable, RPT_DB_URL_<SERVER>, where <SERVER> is the server name upper-cased with
        non-alphanumerics turned to '_'. Run `--list-sources` to print the exact names for a report:

            $ rpt-render report.rpt --list-sources
            report.rpt: reads from 2 data source(s). Set a connection URL for each:
              sales-db/sales [ODBC (RDO)] (12 tables)
                export RPT_DB_URL_SALES_DB='postgres://user:pass@host:5432/dbname'
              hr-db/hr [ODBC (RDO)] (3 tables)
                export RPT_DB_URL_HR_DB='postgres://user:pass@host:5432/dbname'

        A single-server report also accepts the generic RPT_DB_URL / DATABASE_URL shown above.

    SECURITY:
        The connection URL — including any password — is read ONLY from the environment, never from
        a command-line flag, so it does not appear in `ps` output or shell history. rpt-render also
        redacts the password from all of its own log lines. Beyond that, protecting the environment
        is your responsibility: prefer a secrets manager or a root-owned env file over a plaintext
        `export` in a shared shell, and avoid printing the environment in CI logs.

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine/renderer for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
"
);

/// Where output goes.
#[derive(Debug)]
enum Dest {
    File(String),
    Stdout,
}

/// How to source rows.
#[derive(Clone)]
enum DataMode {
    /// Neither flag: saved data if present, else empty.
    Auto,
    /// `--saved`.
    Saved,
    /// `--db`: live fetch from the database URL in the environment (scheme selects the driver).
    Db,
    /// `--xml <path>`: XML / ADO.NET DataSet file (optional `--xsd` and `--xml-table`).
    Xml {
        path: String,
        xsd: Option<String>,
        table: Option<String>,
    },
    /// `--json <path>`: JSON array or multi-table JSON object (optional `--json-table`).
    Json { path: String, table: Option<String> },
    /// `--csv <path>`: RFC 4180 CSV/TSV file (optional `--csv-delimiter`).
    Csv { path: String, delimiter: u8 },
}

/// Parse a `--csv-delimiter` value into a single ASCII byte.
fn parse_csv_delimiter(value: &str) -> Result<u8, String> {
    match value.to_ascii_lowercase().as_str() {
        "tab" | "\\t" | "\t" => Ok(b'\t'),
        "comma" => Ok(b','),
        "semicolon" => Ok(b';'),
        "pipe" => Ok(b'|'),
        _ => {
            let bytes = value.as_bytes();
            if bytes.len() == 1 && bytes[0].is_ascii() {
                Ok(bytes[0])
            } else {
                Err(format!(
                    "--csv-delimiter expects a single ASCII character or 'tab'/'comma'/'semicolon'/'pipe', got {value:?}"
                ))
            }
        }
    }
}

/// Sandboxed directory-backed [`rpt_render::ImageResolver`] for `--image-dir <dir>`.
///
/// Resolves relative paths inside `root` (rejecting `..` traversal) and falls back to basename
/// lookup so legacy Windows formula paths (e.g. `C:\Images\logo.png`) resolve cleanly on Linux.
struct DirImageResolver {
    root: std::path::PathBuf,
}

impl DirImageResolver {
    fn new(dir: &Path) -> Self {
        Self {
            root: std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()),
        }
    }

    fn resolve_within_root(&self, rel: &Path) -> Option<std::path::PathBuf> {
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        let candidate = std::fs::canonicalize(self.root.join(rel)).ok()?;
        candidate.starts_with(&self.root).then_some(candidate)
    }
}

impl rpt_render::ImageResolver for DirImageResolver {
    fn load(&self, location: &str) -> Option<Vec<u8>> {
        let normalized = location.trim().replace('\\', "/");
        if normalized.is_empty() {
            return None;
        }
        let path = self
            .resolve_within_root(Path::new(&normalized))
            .or_else(|| {
                let file_name = normalized.rsplit('/').next().filter(|s| !s.is_empty())?;
                self.resolve_within_root(Path::new(file_name))
            })?;
        std::fs::read(path).ok()
    }
}

/// Read a UTF-8 text datasource from `path`, or from stdin when `path == "-"`.
fn read_text_input(label: &str, path: &str) -> Result<String, RenderError> {
    if path == "-" {
        use std::io::Read as _;
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| RenderError::Io(format!("reading {label} from stdin"), e))?;
        Ok(buf)
    } else {
        std::fs::read_to_string(path)
            .map_err(|e| RenderError::Io(format!("reading {label} {path:?}"), e))
    }
}

/// A `--paper` value: a paper name, case-insensitive, with or without the SDK's `Paper` prefix.
fn parse_paper(name: &str) -> Result<rpt_reader::model::PaperSize, String> {
    use rpt_reader::model::PaperSize as P;
    let key = name.trim().to_ascii_lowercase();
    let key = key.strip_prefix("paper").unwrap_or(&key);
    Ok(match key {
        "a3" => P::PaperA3,
        "a4" => P::PaperA4,
        "a5" => P::PaperA5,
        "b4" => P::PaperB4,
        "b5" => P::PaperB5,
        "letter" => P::PaperLetter,
        "legal" => P::PaperLegal,
        "tabloid" | "11x17" => P::PaperTabloid,
        "ledger" => P::PaperLedger,
        "executive" => P::PaperExecutive,
        "statement" => P::PaperStatement,
        "folio" => P::PaperFolio,
        _ => {
            return Err(format!(
            "--paper: unknown size {name:?} (a3, a4, a5, b4, b5, letter, legal, tabloid, ledger, \
                 executive, statement, folio)"
        ))
        }
    })
}

/// `report` printed on `paper`: the printable area becomes the paper less the report's own margins, in
/// the report's orientation. A size without known dimensions leaves the report unchanged.
fn with_paper(
    report: &rpt_reader::model::Report,
    paper: rpt_reader::model::PaperSize,
) -> rpt_reader::model::Report {
    let mut report = report.clone();
    let po = &mut report.print_options;
    if let Some((short, long)) = paper.std_dims() {
        let (width, height) =
            if po.paper_orientation == rpt_reader::model::PaperOrientation::Landscape {
                (long, short)
            } else {
                (short, long)
            };
        let m = po.margins;
        let (content_w, content_h) = (width - m.left.0 - m.right.0, height - m.top.0 - m.bottom.0);
        if content_w > 0 && content_h > 0 {
            po.paper_size = paper;
            po.content_width = rpt_reader::model::Twips(content_w);
            po.content_height = rpt_reader::model::Twips(content_h);
        }
    }
    report
}

/// A `--selection` value, checked as Crystal syntax up front: a formula that does not parse would
/// otherwise fail on every record and silently drop them all.
fn check_selection(formula: &str) -> Result<String, String> {
    let formula = formula.trim();
    if formula.is_empty() {
        return Err("--selection: the formula is empty".to_string());
    }
    let (_, diagnostics) = rpt_formula::parse(formula, rpt_formula::Syntax::Crystal);
    match diagnostics.first() {
        None => Ok(formula.to_string()),
        Some(d) => Err(format!(
            "--selection: not a valid Crystal formula: {}",
            d.message
        )),
    }
}

/// `selection` ANDed onto `stored` (or standing alone when there is none).
fn and_selection(
    stored: Option<rpt_reader::model::Formula>,
    selection: &str,
) -> Option<rpt_reader::model::Formula> {
    let combined = match stored.map(|f| f.0).filter(|f| !f.trim().is_empty()) {
        Some(stored) => format!("({stored}) and ({selection})"),
        None => selection.to_string(),
    };
    Some(rpt_reader::model::Formula(combined))
}

/// `report` with `selection` ANDed onto its record-selection formula, which a live fetch (`--db`) and the
/// per-record filter read, and onto its saved-data selection, the local filter the engine applies to rows
/// that were already selected when they were saved (embedded saved data). One change covers both sources.
fn with_selection(
    report: &rpt_reader::model::Report,
    selection: &str,
) -> rpt_reader::model::Report {
    let mut report = report.clone();
    let dd = &mut report.data_definition;
    dd.record_selection = and_selection(dd.record_selection.take(), selection);
    dd.saved_data_filter = and_selection(dd.saved_data_filter.take(), selection);
    report
}

/// The parsed command line.
#[derive(Clone)]
struct Cli {
    input: String,
    /// `--worker`: run in persistent JSON-lines batch worker mode (stdin → stdout).
    worker: bool,
    /// `--ufl-pack <common>`: opt-in built-in pure-Rust UFL shim pack.
    ufl_common: bool,
    mode: DataMode,
    params: Vec<(String, String)>,
    locale: Option<String>,
    /// `--paper <size>`: override the report's paper size.
    paper: Option<rpt_reader::model::PaperSize>,
    /// `--selection <formula>`: an extra record-selection formula, ANDed with the report's own.
    selection: Option<String>,
    /// `-f`, `--format <fmt>`: explicit output format override (inferred from `-o` when `None`).
    format: Option<output::OutputFormat>,
    /// `--page <N>`: 1-based page number for single-page SVG output.
    page: Option<usize>,
    /// `--pages <range>`: 1-based page selector applied before writing output.
    pages: Option<output::PageRangeSpec>,
    /// `--burst-group1`: split a grouped report into one output file per Group-1 instance.
    burst_group1: bool,
    /// `--data-only`: for XLSX, emit raw unstyled data cells.
    data_only: bool,
    output: Option<String>,
    level: Level,

    /// `--list-sources`: print the report's live data sources + the env var to set for each, then exit.
    list_sources: bool,
    /// `--system-fonts`: take both halves of the font stack (layout metrics + embedded faces) from the
    /// host's installed library instead of the bundled faces.
    system_fonts: bool,
    /// `--font-dir <dir>`: take both halves of the font stack from `<dir>` plus the bundled fallback,
    /// with no OS font scan.
    font_dir: Option<std::path::PathBuf>,
    /// `--font-map <Legacy=Substitute>`: case-insensitive font family alias map.
    font_map: std::collections::BTreeMap<String, String>,
    /// `--image-dir <dir>`: opt-in sandboxed directory for dynamic `PictureObject.location_formula`
    /// graphic loading.
    image_dir: Option<std::path::PathBuf>,
    /// `--crystal-font-scale`: apply Crystal SP40's `ForceLargerFonts=0` cell-height font scale
    /// factor when drawing non-chart/image text in PDF output.
    crystal_font_scale: bool,
    /// `--pdfa <level>` / `--pdfua`: the archival or accessibility standard to export against,
    /// checked at serialization time. Default [`rpt_render::Conformance::None`] — an ordinary PDF.
    conformance: rpt_render::Conformance,
    /// `--tagged`: emit a structure tree while claiming no standard.
    tagged: bool,
    /// `--lang <tag>`: the document's natural language. Nothing else can supply it — no report
    /// stores one.
    language: Option<String>,
    /// `--title <text>`: the document's title, overriding the report's own summary title.
    title: Option<String>,
    /// `--alt <Object>=<text>`: alternate text per figure, in flag order. An empty text marks the
    /// graphic decorative.
    alt_text: Vec<(String, String)>,
}

impl Cli {
    /// The face library this run renders from — one value for both halves, so the metrics text is laid
    /// out to and the faces the PDF embeds can never disagree.
    fn fonts(&self) -> rpt_render::FontSource {
        if let Some(dir) = &self.font_dir {
            rpt_render::FontSource::Dir(dir.clone())
        } else if self.system_fonts {
            rpt_render::FontSource::System
        } else {
            rpt_render::FontSource::Bundled
        }
    }

    /// Build the opt-in [`rpt_render::UflRegistry`] when `--ufl-pack common` was selected.
    fn ufl_registry(&self) -> Option<rpt_render::UflRegistry> {
        self.ufl_common
            .then(rpt_render::UflRegistry::with_common_ufls)
    }

    /// Whether this run builds a structure tree: asked for outright, or implied by a conformance
    /// level that cannot be claimed without one.
    fn tagged(&self) -> bool {
        self.tagged || self.conformance.requires_tagging()
    }

    /// The document semantics for this run: what the report itself states
    /// ([`rpt_render::semantics_of`]), with each explicitly passed flag layered on top.
    ///
    /// The report's own facts are read **only for a tagged run**. They are metadata the backend
    /// writes whenever they are set, so deriving a title for every render would move the bytes of
    /// every existing invocation; a flag the user typed is a different matter and always applies.
    fn semantics(&self, report: &rpt_reader::model::Report) -> rpt_render::Semantics {
        let mut semantics = match self.tagged() {
            true => rpt_render::semantics_of(report),
            false => rpt_render::Semantics::default(),
        };
        if let Some(title) = &self.title {
            semantics.title = Some(title.clone());
        }
        if let Some(language) = &self.language {
            semantics.language = Some(language.clone());
        }
        for (object, text) in &self.alt_text {
            semantics.alt_text.insert(object.clone(), text.clone());
        }
        semantics
    }

    /// The backend options this run writes its PDF with. A run that passes none of the output flags
    /// yields exactly [`rpt_render::PdfOptions::default()`], so the ordinary render's bytes are
    /// untouched by any of these features existing.
    ///
    /// `created` is left unset: the backend then writes no date for an ordinary render and the epoch
    /// for a conforming one (PDF/A requires a date), so neither reads the host clock and both stay
    /// reproducible.
    fn pdf_options(&self, semantics: rpt_render::Semantics) -> rpt_render::PdfOptions {
        rpt_render::PdfOptions {
            fonts: self.fonts(),
            font_map: self.font_map.clone(),
            crystal_font_scale: self.crystal_font_scale,
            conformance: self.conformance,
            created: None,
            producer: rpt_render::Producer::default(),
            tagged: self.tagged,
            semantics,
        }
    }
}

/// Parse a `--pdfa` level. The spelling is the PDF/A part+level (`1b`, `2a`, …), case-insensitive
/// and tolerant of the `pdf/a-` prefix people write out of habit.
fn parse_pdfa(value: &str) -> Result<rpt_render::Conformance, String> {
    let v = value.to_ascii_lowercase();
    match v.trim_start_matches("pdf/a-").trim_start_matches("pdfa-") {
        "1b" => Ok(rpt_render::Conformance::PdfA1b),
        "2b" => Ok(rpt_render::Conformance::PdfA2b),
        "3b" => Ok(rpt_render::Conformance::PdfA3b),
        "1a" => Ok(rpt_render::Conformance::PdfA1a),
        "2a" => Ok(rpt_render::Conformance::PdfA2a),
        "3a" => Ok(rpt_render::Conformance::PdfA3a),
        _ => Err(format!(
            "--pdfa takes 1b, 2b, 3b, 1a, 2a or 3a (the PDF/A part and level to export against), \
             got {value:?}. The 'a' levels additionally require a tagged structure tree, the \
             document's language (--lang) and alternate text for every figure (--alt). For PDF/UA-1, \
             pass --pdfua."
        )),
    }
}

/// What a tagged run is committed to, as one line: each semantic fact the structure tree carries and
/// where it came from. A refusal a moment later then reads against what was actually supplied.
fn describe_semantics(cli: &Cli, semantics: &rpt_render::Semantics) -> String {
    let title = match (&semantics.title, &cli.title) {
        (Some(t), Some(_)) => format!("title {t:?} (--title)"),
        (Some(t), None) => format!("title {t:?} (from the report)"),
        (None, _) => "no title (pass --title)".to_string(),
    };
    let language = match &semantics.language {
        Some(l) => format!("language {l:?} (--lang)"),
        None => "no language (pass --lang)".to_string(),
    };
    let from_flags: std::collections::BTreeSet<&str> =
        cli.alt_text.iter().map(|(o, _)| o.as_str()).collect();
    format!(
        "tagging: emitting a structure tree — {title}, {language}, {} figure description(s) ({} \
         from --alt, the rest from stored ToolTipText)",
        semantics.alt_text.len(),
        from_flags.len()
    )
}

/// Print the font library a render would actually use: how many faces, where they came from, which
/// directories were searched, and what the three generics resolve to.
///
/// Built from the same [`rpt_render::FontSource`] a render would build, so the listing cannot claim
/// something the renderer does not see. `verbose` adds a line per face with its path.
fn list_fonts_report(system_fonts: bool, font_dir: Option<&std::path::Path>, verbose: bool) {
    let source = if let Some(dir) = font_dir {
        rpt_render::FontSource::Dir(dir.to_path_buf())
    } else if system_fonts {
        rpt_render::FontSource::System
    } else {
        rpt_render::FontSource::Bundled
    };
    let inv = source.load().inventory();
    let (bundled, external) = (inv.bundled_count(), inv.system_count());

    let (source_label, ext_label, hint) = if let Some(dir) = font_dir {
        (format!("dir ({})", dir.display()), "dir", "")
    } else if system_fonts {
        ("system".to_string(), "system", "")
    } else {
        (
            "bundled".to_string(),
            "system",
            " (default; pass --system-fonts or --font-dir <dir> for external faces)",
        )
    };

    println!(
        "fonts: {} available ({bundled} bundled, {external} {ext_label}) — source: {source_label}{hint}",
        inv.faces.len(),
    );
    println!(
        "generics: sans-serif = {}, serif = {}, monospace = {}",
        inv.sans_serif, inv.serif, inv.monospace
    );

    // Printed whether or not a scan happened, and whether or not each exists: a directory that was
    // searched and found empty explains an absent font far better than its silent absence from a list.
    if let Some(dir) = font_dir {
        let mark = if dir.is_dir() { "found " } else { "missing" };
        println!("\nsearched font directory:");
        println!("  [{mark}] {}", dir.display());
    } else {
        println!("\nsearched for system fonts:");
        if system_fonts {
            for dir in rpt_render::system_font_dirs() {
                let mark = if dir.is_dir() { "found " } else { "missing" };
                println!("  [{mark}] {}", dir.display());
            }
        } else {
            println!("  (none — the bundled faces are compiled in, so no directory is read)");
        }
    }

    if !verbose {
        println!("\nrun with -v for the per-face listing");
        return;
    }
    println!("\nfaces:");
    for f in &inv.faces {
        let origin = match &f.path {
            Some(p) if f.index == 0 => p.display().to_string(),
            Some(p) => format!("{}#{}", p.display(), f.index),
            None => "<compiled in>".to_string(),
        };
        println!(
            "  {:<28} {:<8} w{:<4} {:<10}{} {}",
            f.family,
            f.style,
            f.weight,
            f.stretch,
            if f.monospaced { " mono" } else { "     " },
            origin
        );
    }
}

fn main() -> ExitCode {
    error::install_panic_hook();
    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(Some(cli)) => cli,
        Ok(None) => return ExitCode::SUCCESS, // --help / --version
        Err(msg) => {
            eprintln!("rpt-render: {msg}\n");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    let log = Log::new(cli.level);
    match run(&cli, &log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log.error(error::full_chain(&err));
            // The actionable detail the driver offered — the failing statement, the `rpt sql` pointer —
            // printed under the message rather than crammed into it.
            if let Some(hint) = err.hint() {
                log.error(hint);
            }
            ExitCode::from(1)
        }
    }
}

/// Parse argv into a [`Cli`]. `Ok(None)` means `--help` or `--version` was shown.
fn parse_args(args: impl Iterator<Item = String>) -> Result<Option<Cli>, String> {
    let mut input: Option<String> = None;
    let mut mode_saved = false;
    let mut mode_db = false;
    let mut xml_path: Option<String> = None;
    let mut xml_xsd: Option<String> = None;
    let mut xml_table: Option<String> = None;
    let mut json_path: Option<String> = None;
    let mut json_table: Option<String> = None;
    let mut csv_path: Option<String> = None;
    let mut csv_delimiter: Option<u8> = None;
    let mut list_sources = false;
    let mut list_fonts = false;
    let mut params: Vec<(String, String)> = Vec::new();
    let mut locale: Option<String> = None;
    let mut paper: Option<rpt_reader::model::PaperSize> = None;
    let mut selection: Option<String> = None;
    let mut format: Option<output::OutputFormat> = None;
    let mut page: Option<usize> = None;
    let mut pages: Option<output::PageRangeSpec> = None;
    let mut burst_group1 = false;
    let mut worker_mode = false;
    let mut ufl_common = false;
    let mut data_only = false;
    let mut output: Option<String> = None;
    let mut verbose = false;
    let mut quiet = false;
    let mut system_fonts = false;
    let mut font_dir: Option<std::path::PathBuf> = None;
    let mut font_map: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut image_dir: Option<std::path::PathBuf> = None;
    let mut crystal_font_scale = false;
    let mut pdfa: Option<rpt_render::Conformance> = None;
    let mut pdfua = false;
    let mut tagged = false;
    let mut language: Option<String> = None;
    let mut title: Option<String> = None;
    let mut alt_text: Vec<(String, String)> = Vec::new();

    let mut args = args;
    while let Some(arg) = args.next() {
        let mut take = |flag: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("{flag} needs a value"))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("{VERSION}");
                return Ok(None);
            }
            "--saved" => mode_saved = true,
            "--db" => mode_db = true,
            "--xml" => xml_path = Some(take("--xml")?),
            "--xsd" => xml_xsd = Some(take("--xsd")?),
            "--xml-table" => xml_table = Some(take("--xml-table")?),
            "--json" => json_path = Some(take("--json")?),
            "--json-table" => json_table = Some(take("--json-table")?),
            "--csv" => csv_path = Some(take("--csv")?),
            "--csv-delimiter" => {
                csv_delimiter = Some(parse_csv_delimiter(&take("--csv-delimiter")?)?);
            }
            "--list-sources" => list_sources = true,
            "--list-fonts" => list_fonts = true,
            "-p" | "--param" => {
                let p = take("--param")?;
                match p.split_once('=') {
                    Some((n, v)) => params.push((n.to_string(), v.to_string())),
                    None => return Err(format!("--param must be Name=Value, got {p:?}")),
                }
            }
            "--locale" => locale = Some(take("--locale")?),
            "--paper" => paper = Some(parse_paper(&take("--paper")?)?),
            "--selection" => selection = Some(check_selection(&take("--selection")?)?),
            "--system-fonts" => system_fonts = true,
            "--font-dir" => font_dir = Some(std::path::PathBuf::from(take("--font-dir")?)),
            "--font-map" => {
                let raw = take("--font-map")?;
                match raw.split_once('=') {
                    Some((from, to)) if !from.trim().is_empty() && !to.trim().is_empty() => {
                        font_map.insert(from.trim().to_string(), to.trim().to_string());
                    }
                    _ => {
                        return Err(format!(
                            "--font-map must be LegacyFamily=SubstituteFamily (both non-empty), \
                             got {raw:?}"
                        ));
                    }
                }
            }
            "--image-dir" => image_dir = Some(std::path::PathBuf::from(take("--image-dir")?)),
            "--crystal-font-scale" => crystal_font_scale = true,
            "--pdfa" => pdfa = Some(parse_pdfa(&take("--pdfa")?)?),
            "--pdfua" => pdfua = true,
            "--tagged" => tagged = true,
            "--lang" => language = Some(take("--lang")?),
            "--title" => title = Some(take("--title")?),
            "--alt" => {
                let a = take("--alt")?;
                match a.split_once('=') {
                    // An empty text is meaningful — the alt="" convention — so it is kept, not dropped.
                    Some((object, text)) => alt_text.push((object.to_string(), text.to_string())),
                    None => {
                        return Err(format!(
                        "--alt must be Object=Text (an empty Text marks the graphic decorative), \
                             got {a:?}"
                    ))
                    }
                }
            }
            "-f" | "--format" => format = Some(output::OutputFormat::parse(&take("--format")?)?),
            "--page" => {
                let raw = take("--page")?;
                let parsed: usize = raw.parse().map_err(|_| {
                    format!("--page expects a positive 1-based integer, got {raw:?}")
                })?;
                if parsed == 0 {
                    return Err("--page is 1-based and must be >= 1".to_string());
                }
                page = Some(parsed);
            }
            "--pages" => {
                pages = Some(output::PageRangeSpec::parse(&take("--pages")?)?);
            }
            "--burst-group1" => burst_group1 = true,
            "--worker" => worker_mode = true,
            "--ufl-pack" => {
                let pack = take("--ufl-pack")?;
                match pack.trim().to_ascii_lowercase().as_str() {
                    "common" => ufl_common = true,
                    other => {
                        return Err(format!("--ufl-pack expects `common`, got {other:?}"));
                    }
                }
            }
            "--data-only" => data_only = true,
            "-o" | "--output" => output = Some(take("--output")?),
            "-v" | "--verbose" => verbose = true,
            "-q" | "--quiet" => quiet = true,
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option {other:?}"));
            }
            _ => {
                if input.replace(arg).is_some() {
                    return Err("expected exactly one <file.rpt>".to_string());
                }
            }
        }
    }

    if system_fonts && font_dir.is_some() {
        return Err("--system-fonts and --font-dir are mutually exclusive".to_string());
    }

    // `--list-fonts` answers "what faces does this machine offer", which is not a question about a
    // report — so it prints and exits before the input is required, unlike `--list-sources`.
    if list_fonts {
        list_fonts_report(system_fonts, font_dir.as_deref(), verbose);
        return Ok(None);
    }

    let input = if worker_mode {
        if input.is_some() {
            return Err(
                "--worker reads per-job `input` paths from stdin JSON-lines and takes no \
                 positional <file.rpt>"
                    .to_string(),
            );
        }
        String::new()
    } else {
        input.ok_or("missing <file.rpt>")?
    };
    let mut selected_sources: Vec<&'static str> = Vec::new();
    if mode_saved {
        selected_sources.push("--saved");
    }
    if mode_db {
        selected_sources.push("--db");
    }
    if xml_path.is_some() {
        selected_sources.push("--xml");
    }
    if json_path.is_some() {
        selected_sources.push("--json");
    }
    if csv_path.is_some() {
        selected_sources.push("--csv");
    }
    if selected_sources.len() > 1 {
        return Err(format!(
            "{} and {} are mutually exclusive",
            selected_sources[0], selected_sources[1]
        ));
    }
    if xml_table.is_some() && xml_path.is_none() {
        return Err("--xml-table requires --xml".to_string());
    }
    if xml_xsd.is_some() && xml_path.is_none() {
        return Err("--xsd requires --xml".to_string());
    }
    if json_table.is_some() && json_path.is_none() {
        return Err("--json-table requires --json".to_string());
    }
    if csv_delimiter.is_some() && csv_path.is_none() {
        return Err("--csv-delimiter requires --csv".to_string());
    }
    if verbose && quiet {
        return Err("--verbose and --quiet are mutually exclusive".to_string());
    }
    // One document, one conformance claim: a file cannot be exported against two standards at once,
    // and silently honouring whichever was parsed last would write a claim the caller did not choose.
    let conformance = match (pdfua, pdfa) {
        (true, Some(level)) => {
            return Err(format!(
                "--pdfua and --pdfa {level} are mutually exclusive — a document is exported against \
                 one standard. PDF/A-1a/2a/3a already carry the level-A accessibility requirements."
            ))
        }
        (true, None) => rpt_render::Conformance::PdfUa1,
        (false, Some(level)) => level,
        (false, None) => rpt_render::Conformance::None,
    };
    let mode = match (mode_db, mode_saved, xml_path, json_path, csv_path) {
        (true, _, _, _, _) => DataMode::Db,
        (_, true, _, _, _) => DataMode::Saved,
        (_, _, Some(path), _, _) => DataMode::Xml {
            path,
            xsd: xml_xsd,
            table: xml_table,
        },
        (_, _, _, Some(path), _) => DataMode::Json {
            path,
            table: json_table,
        },
        (_, _, _, _, Some(path)) => DataMode::Csv {
            path,
            delimiter: csv_delimiter.unwrap_or(b','),
        },
        (false, false, None, None, None) => DataMode::Auto,
    };
    let effective_format = resolve_format(format, output.as_deref())?;
    if data_only && effective_format != output::OutputFormat::Xlsx {
        return Err(
            "--data-only only applies to XLSX output (--format xlsx / -o out.xlsx)".to_string(),
        );
    }
    if page.is_some() && pages.is_some() {
        return Err("--page and --pages are mutually exclusive".to_string());
    }
    if page.is_some() && effective_format != output::OutputFormat::Svg {
        return Err("--page only applies to SVG output (--format svg / -o out.svg)".to_string());
    }
    if burst_group1 && matches!(output.as_deref(), None | Some("-")) {
        return Err(
            "--burst-group1 requires an output directory via -o <dir> (cannot write multiple \
             bursted files to stdout)"
                .to_string(),
        );
    }
    if (pdfa.is_some() || pdfua || tagged) && effective_format != output::OutputFormat::Pdf {
        return Err(format!(
            "--pdfa / --pdfua / --tagged only apply to PDF output (selected format: {})",
            effective_format.label()
        ));
    }

    let level = if quiet {
        Level::Quiet
    } else if verbose {
        Level::Verbose
    } else {
        Level::Normal
    };

    Ok(Some(Cli {
        input,
        worker: worker_mode,
        ufl_common,
        mode,
        params,
        locale,
        paper,
        selection,
        format,
        page,
        pages,
        burst_group1,
        data_only,
        output,
        level,
        list_sources,
        system_fonts,
        font_dir,
        font_map,
        image_dir,
        crystal_font_scale,
        conformance,
        tagged,
        language,
        title,
        alt_text,
    }))
}

fn run(cli: &Cli, log: &Log) -> Result<(), RenderError> {
    if cli.worker {
        return worker::run_worker(cli, log);
    }
    let started = Instant::now();

    // Open + decode (`.rpt` or `.rpt.kdl`).
    let loaded = rpt_render::ReportDocument::load(&cli.input)?;
    let paper_report;
    let selected_report;
    let mut report = loaded.report();
    if let Some(paper) = cli.paper {
        paper_report = with_paper(report, paper);
        report = &paper_report;
    }
    if let Some(selection) = &cli.selection {
        selected_report = with_selection(report, selection);
        report = &selected_report;
    }

    // An unrecognized record becomes a default rather than an error, so an incomplete decode would
    // otherwise render as a confident-looking page with content silently missing.
    if let Some(rpt) = loaded.inner() {
        if let Some(w) = rpt.decode_coverage().warning() {
            log.warn(Comp::Decode, w);
        }
    }

    // `--list-sources`: print the report's live sources + the exact env var for each, then exit
    // (before any render-prep logging, so the listing stands alone).
    if cli.list_sources {
        return list_sources(&cli.input, report);
    }

    // Resolve output destination + format first, so we can report them up front.
    let (dest, effective_format) = resolve_output(cli)?;
    log.info(
        Comp::Render,
        format!(
            "rendering {:?} → {} ({})",
            cli.input,
            match &dest {
                Dest::File(p) => p.as_str(),
                Dest::Stdout => "stdout",
            },
            effective_format.label()
        ),
    );
    if !report.subreports.is_empty() {
        log.detail(
            Comp::Decode,
            format!("report has {} subreport(s)", report.subreports.len()),
        );
    }

    let render_locale = resolve_locale(cli, log);
    if let Some(dir) = &cli.font_dir {
        if !dir.is_dir() {
            return Err(RenderError::Io(
                format!("--font-dir `{}` is not a readable directory", dir.display()),
                std::io::Error::new(std::io::ErrorKind::NotFound, "directory not found"),
            ));
        }
    }
    let fonts = cli.fonts();
    log.detail(
        Comp::Render,
        match &fonts {
            rpt_render::FontSource::Bundled => {
                "fonts: the bundled faces — reproducible on any machine (--system-fonts or \
                 --font-dir <dir> loads external faces)"
                    .to_string()
            }
            rpt_render::FontSource::System => {
                "fonts: the host's installed library (--system-fonts) — the output depends on this \
                 machine's faces"
                    .to_string()
            }
            rpt_render::FontSource::Dir(dir) => format!(
                "fonts: directory `{}` plus bundled fallback (--font-dir)",
                dir.display()
            ),
        },
    );
    // The archival claim is checked at serialization, so say up front what the render is committed to
    // — a later conformance failure then reads as this flag's consequence rather than a render bug.
    if cli.conformance != rpt_render::Conformance::None {
        log.info(
            Comp::Render,
            format!(
                "conformance: exporting against {} — the render fails if the document does not meet it",
                cli.conformance
            ),
        );
    }
    // The semantics are resolved here, from the report, rather than at write time: what the report
    // states and what the caller had to state are worth logging before the pipeline runs, so a later
    // refusal reads against a listing of what was actually supplied.
    let semantics = cli.semantics(report);
    if cli.tagged() {
        log.info(Comp::Render, describe_semantics(cli, &semantics));
    }
    let parameters = report_parameters(report, cli, log)?;

    // Enumerate + log the report's data sources, then bind the main-scope row source (validating and
    // fetching live for `--db`). Bindings are owned by `rows` so `&dyn RowSource` can borrow from it.
    let rows = resolve_rows(cli, report, &parameters, log)?;
    let source: &dyn RowSource = rows.source.as_ref();

    // Capture the render's as-of instant once, so the record-selection pass and the layout pass share
    // a single fixed value for the date/time specials (`CurrentDate`/…) — the whole render is
    // deterministic for one invocation.
    let as_of = rpt_render::default_as_of();

    // Build the dataset (applies record selection, grouping) + attach parameters. Selection and
    // grouping formulas resolve `{?Param}` against the same values, so a parameter-filtered report
    // keeps the rows the parameters select.
    // The pipeline fails open: a selection formula that errors drops the row, a {@formula} that errors
    // resolves to Null. The sink is what makes those failures reachable — without it this command can
    // render zero rows from non-empty saved data and report success.
    let ufl_registry = cli.ufl_registry();
    let ufls = ufl_registry.as_ref();
    let data_sink = rpt_data::CollectingSink::new();
    let mut dataset = rpt_data::build_dataset_opts(
        source,
        &report.data_definition,
        rpt_data::DatasetOptions {
            params: Some(&parameters),
            sink: Some(&data_sink),
            datetime: Some(as_of),
            ufls,
            ..Default::default()
        },
    );
    dataset.params = parameters;
    let selected_rows = dataset.iter_detail_rows().len();
    let data_diagnostics = rpt_render::data_diagnostics::from_evals(&data_sink.into_diagnostics());

    // With --db, --xml, or --json, subreports fetch/resolve rows from that source; otherwise they use saved data.
    #[cfg(feature = "db")]
    let live_scope;
    let scope_data: Option<&dyn rpt_render::ScopeData> = if let Some(ds) = &rows.xml_dataset {
        Some(ds as &dyn rpt_render::ScopeData)
    } else if let Some(ds) = &rows.json_dataset {
        Some(ds as &dyn rpt_render::ScopeData)
    } else {
        #[cfg(feature = "db")]
        match &rows.resolver {
            Some(r) => {
                live_scope = datasource::LiveScopeData {
                    resolver: r,
                    log,
                    params: &dataset.params,
                    report_label: &rows.report_label,
                    cache: Default::default(),
                };
                Some(&live_scope)
            }
            None => None,
        }
        #[cfg(not(feature = "db"))]
        None
    };

    let image_resolver = cli.image_dir.as_deref().map(DirImageResolver::new);
    if !cli.font_map.is_empty() {
        let pairs: Vec<String> = cli
            .font_map
            .iter()
            .map(|(k, v)| format!("{k} -> {v}"))
            .collect();
        log.detail(Comp::Render, format!("font-map: {}", pairs.join(", ")));
    }
    let pdf_opts = cli.pdf_options(semantics);
    let out_opts = output::OutputOptions {
        format: effective_format,
        page: cli.page,
        data_only: cli.data_only,
    };

    if cli.burst_group1 {
        if report.data_definition.groups.is_empty() {
            return Err(RenderError::Output(
                "--burst-group1 requires a report with at least one Group (Group 1); this report \
                 defines no groups"
                    .to_string(),
            ));
        }
        let Dest::File(out_dir_str) = &dest else {
            return Err(RenderError::Output(
                "--burst-group1 requires an output directory via -o <dir>".to_string(),
            ));
        };
        let out_dir = Path::new(out_dir_str);
        std::fs::create_dir_all(out_dir)
            .map_err(|e| RenderError::Io(format!("cannot create directory {out_dir_str:?}"), e))?;
        report_diagnostics(data_diagnostics.iter(), log);
        let mut total_pages = 0usize;
        let group_count = dataset.groups.len();
        for (idx, group) in dataset.groups.iter().enumerate() {
            let group_rows = collect_group_rows(group);
            let slice_src = SliceRowSource {
                columns: dataset.columns.clone(),
                rows: group_rows,
            };
            let mut group_ds = rpt_data::build_dataset_opts(
                &slice_src,
                &report.data_definition,
                rpt_data::DatasetOptions {
                    params: Some(&dataset.params),
                    datetime: Some(as_of),
                    ufls,
                    ..Default::default()
                },
            );
            group_ds.params = dataset.params.clone();
            let mut doc = rpt_render::render_with(
                report,
                rpt_render::RenderOptions {
                    datasource: rpt_render::RenderSource::Dataset(&group_ds),
                    locale: render_locale,
                    scope: scope_data,
                    as_of: Some(as_of),
                    fonts: fonts.clone(),
                    font_map: cli.font_map.clone(),
                    image_resolver: image_resolver
                        .as_ref()
                        .map(|r| r as &dyn rpt_render::ImageResolver),
                    ufls,
                    ..Default::default()
                },
            );
            report_diagnostics(doc.diagnostics.iter(), log);
            if let Some(spec) = &cli.pages {
                let selected = spec.resolve(doc.pages.len()).map_err(RenderError::Output)?;
                doc = doc.slice_pages(&selected);
            }
            total_pages += doc.pages.len();
            let stem = format!("{:03}-{}", idx + 1, output::burst_slug(&group.key));
            let file_path = if effective_format == output::OutputFormat::Svg
                && cli.page.is_none()
                && doc.pages.len() > 1
            {
                out_dir.join(&stem)
            } else {
                out_dir.join(format!("{stem}.{}", effective_format.extension()))
            };
            let group_dest = Dest::File(file_path.to_string_lossy().into_owned());
            output::write_output(&group_dest, &doc, &pdf_opts, &out_opts, log)?;
        }
        let warns = log.warning_count();
        log.info(
            Comp::Render,
            format!(
                "done: bursted {group_count} Group-1 file(s) ({total_pages} page(s) total) from \
                 {selected_rows} row(s) into {out_dir_str} in {} ms{}",
                started.elapsed().as_millis(),
                match warns {
                    0 => String::new(),
                    n => format!(" — {n} warning(s)"),
                }
            ),
        );
        return Ok(());
    }

    // The dataset is already built (its rows were fetched/selected above and its params attached), so
    // hand it to the one render entry point as a pre-built source; scope + locale ride along in the
    // options. The datasource itself already succeeded, so this render cannot fail.
    let mut doc = rpt_render::render_with(
        report,
        rpt_render::RenderOptions {
            datasource: rpt_render::RenderSource::Dataset(&dataset),
            locale: render_locale,
            scope: scope_data,
            as_of: Some(as_of),
            fonts,
            font_map: cli.font_map.clone(),
            image_resolver: image_resolver
                .as_ref()
                .map(|r| r as &dyn rpt_render::ImageResolver),
            ufls,
            ..Default::default()
        },
    );

    // Surface every pipeline diagnostic — the data pipeline's (built above, so they are not in
    // `doc.diagnostics`) followed by layout/render's — into the CLI's channels and summary count.
    report_diagnostics(data_diagnostics.iter().chain(&doc.diagnostics), log);

    if let Some(spec) = &cli.pages {
        let selected = spec.resolve(doc.pages.len()).map_err(RenderError::Output)?;
        doc = doc.slice_pages(&selected);
    }

    output::write_output(&dest, &doc, &pdf_opts, &out_opts, log)?;

    // End-of-run summary (always, unless quiet): selected rows → pages, wall-clock, warning count.
    let warns = log.warning_count();
    log.info(
        Comp::Render,
        format!(
            "done: {selected_rows} row(s) → {} page(s) in {} ms{}",
            doc.pages.len(),
            started.elapsed().as_millis(),
            match warns {
                0 => String::new(),
                n => format!(" — {n} warning(s)"),
            }
        ),
    );
    Ok(())
}

/// Collect every detail row owned by one [`rpt_data::GroupInstance`] (depth-first across nested
/// subgroups and hierarchical children) in report order.
fn collect_group_rows(group: &rpt_data::GroupInstance) -> Vec<rpt_data::Row> {
    fn walk(g: &rpt_data::GroupInstance, out: &mut Vec<rpt_data::Row>) {
        out.extend(g.details.iter().cloned());
        for sub in &g.subgroups {
            walk(sub, out);
        }
        for child in &g.hierarchy_children {
            walk(child, out);
        }
    }
    let mut rows = Vec::new();
    walk(group, &mut rows);
    rows
}

/// An in-memory [`RowSource`] wrapping one pre-selected Group-1 slice for `--burst-group1`.
struct SliceRowSource {
    columns: Vec<rpt_data::Column>,
    rows: Vec<rpt_data::Row>,
}

impl RowSource for SliceRowSource {
    fn columns(&self) -> &[rpt_data::Column] {
        &self.columns
    }

    fn rows(&self) -> Vec<rpt_data::Row> {
        self.rows.clone()
    }

    fn already_selected(&self) -> bool {
        true
    }
}

/// Print pipeline diagnostics, collapsing repeats.
///
/// The same failure recurs per row — one broken selection formula over 600 rows is 600 identical
/// diagnostics — so identical ones are reported once with a count and the first occurrence's location.
/// Collapsing belongs here, in the presentation layer: the sink keeps every occurrence for a caller
/// that wants them, and a screen of identical lines would bury the summary that explains the problem.
fn report_diagnostics<'a>(diagnostics: impl Iterator<Item = &'a rpt_pages::Diagnostic>, log: &Log) {
    use std::collections::HashMap;

    type Key = (
        rpt_pages::Severity,
        rpt_pages::DiagnosticKind,
        String,
        Option<String>,
    );

    // Keyed on everything but the location, which is what varies between repeats. Insertion order is
    // tracked separately so output order still follows the pipeline.
    let mut order: Vec<Key> = Vec::new();
    let mut seen: HashMap<Key, (usize, String)> = HashMap::new();
    for d in diagnostics {
        let key = (d.severity, d.kind, d.message.clone(), d.source.clone());
        match seen.get_mut(&key) {
            Some((count, _)) => *count += 1,
            None => {
                seen.insert(key.clone(), (1, d.describe()));
                order.push(key);
            }
        }
    }
    for key in order {
        let (count, first) = &seen[&key];
        let msg = match count {
            1 => first.clone(),
            n => format!("{first} — and {} more like it", n - 1),
        };
        let comp = match key.1 {
            rpt_pages::DiagnosticKind::RecordSelection
            | rpt_pages::DiagnosticKind::GroupSelection
            | rpt_pages::DiagnosticKind::UnsupportedGroupCondition
            | rpt_pages::DiagnosticKind::TypeCoercion => Comp::Data,
            _ => Comp::Layout,
        };
        match key.0 {
            rpt_pages::Severity::Error => log.error_at(comp, msg),
            rpt_pages::Severity::Warning => log.warn(comp, msg),
        }
    }
}

/// Resolve the effective output format from an explicit `--format` or `-o`'s extension.
fn resolve_format(
    explicit: Option<output::OutputFormat>,
    output: Option<&str>,
) -> Result<output::OutputFormat, String> {
    if let Some(fmt) = explicit {
        return Ok(fmt);
    }
    if let Some(path) = output.filter(|p| *p != "-") {
        if let Some(inferred) = output::OutputFormat::from_extension(path)? {
            return Ok(inferred);
        }
    }
    Ok(output::OutputFormat::Pdf)
}

/// Resolve the output destination and effective format.
fn resolve_output(cli: &Cli) -> Result<(Dest, output::OutputFormat), RenderError> {
    let fmt = resolve_format(cli.format, cli.output.as_deref()).map_err(RenderError::Output)?;
    let dest = match cli.output.as_deref() {
        None | Some("-") => Dest::Stdout,
        Some(path) => Dest::File(path.to_string()),
    };
    Ok((dest, fmt))
}

/// Resolve the effective render locale from `--locale` / the host environment (see [`locale`]),
/// logging the chosen tag and its source, and warning when the tag falls outside the built-in table
/// (so the render silently uses the en-US fallback for separators/month names).
fn resolve_locale(cli: &Cli, log: &Log) -> rpt_render::Locale {
    // Resolve the tag, then map it to a built-in render locale (separators + month/day names + AM/PM),
    // merged with each field's stored format at render time.
    let (loc_tag, loc_src) = locale::resolve(cli.locale.as_deref());
    let render_locale = rpt_render::Locale::from_tag(&loc_tag);
    log.info(
        Comp::Entry,
        format!(
            "locale: {loc_tag} (from {}) → formatting as {}",
            loc_src.label(),
            render_locale.tag
        ),
    );
    if rpt_render::Locale::lookup(&loc_tag).is_none() {
        log.warn(
            Comp::Entry,
            format!(
            "locale {loc_tag:?} is not in the built-in table (en-US, en-GB, de-DE, fr-FR, es-ES, \
             it-IT, nb-NO); formatting with the en-US fallback"
        ),
        );
    }
    render_locale
}

/// Coerce the `--param` pairs to the report's declared parameter types (see [`params`]), logging each
/// effective value. When the report declares parameters but none were supplied, warn with the list of
/// expected inputs (the render then uses each parameter's default).
fn report_parameters(
    report: &rpt_reader::model::Report,
    cli: &Cli,
    log: &Log,
) -> Result<rpt_data::Parameters, RenderError> {
    let (parameters, resolved) = params::build(report, &cli.params, log)?;
    if resolved.is_empty() {
        let declared = params::declared(report);
        if declared.is_empty() {
            log.detail(Comp::Entry, "report declares no parameters");
        } else {
            log.warn(Comp::Entry, params::missing_values_warning(&declared));
        }
    } else {
        for p in &resolved {
            log.info(
                Comp::Entry,
                format!("param {}: {} = {}", p.name, p.type_name, p.display),
            );
        }
    }
    Ok(parameters)
}

/// The resolved main-scope row source, plus (on the `--db` path) the connection resolver and report
/// label that also feed each subreport scope its live rows via [`datasource::LiveScopeData`].
struct ResolvedRows {
    source: Box<dyn RowSource>,
    /// Parsed XML / ADO.NET DataSet (`Some` on the `--xml` path) for subreport scopes.
    xml_dataset: Option<rpt_db_xml::XmlDataSet>,
    /// Parsed JSON dataset (`Some` on the `--json` path) for subreport scopes.
    json_dataset: Option<rpt_db_json::JsonDataSet>,
    /// The live-connection resolver, `Some` only on the `--db` path; drives the subreport live fetches.
    #[cfg(feature = "db")]
    resolver: Option<datasource::Resolver>,
    /// The report's file name, tagged into every SQL sent to the DB (query-log provenance).
    #[cfg(feature = "db")]
    report_label: String,
}

/// Enumerate and log the report's data sources, then bind the main-scope row source. `--db` validates
/// every connection URL up front and fetches live rows (also returning the resolver so subreports
/// fetch live); `--saved`/auto use the report's embedded saved data, or an empty source when absent.
fn resolve_rows(
    cli: &Cli,
    report: &rpt_reader::model::Report,
    parameters: &rpt_data::Parameters,
    log: &Log,
) -> Result<ResolvedRows, RenderError> {
    // `parameters` binds only into the `--db` WHERE push-down; unused on a DB-free build.
    #[cfg(not(feature = "db"))]
    let _ = parameters;

    // Always enumerate the report's data sources so the user sees what it reads from.
    let sources = datasource::enumerate(report);
    if sources.iter().any(|s| s.needs_credentials()) {
        log.info(
            Comp::Data,
            format!(
                "report uses {} data source(s):",
                sources.iter().filter(|s| s.needs_credentials()).count()
            ),
        );
        for s in sources.iter().filter(|s| s.needs_credentials()) {
            log.info(Comp::Data, format!("  - {}", s.describe()));
        }
    }

    // The report's file name, tagged into every SQL sent to the DB (query-log provenance).
    #[cfg(feature = "db")]
    let report_label: String = std::path::Path::new(&cli.input)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| cli.input.clone());

    match &cli.mode {
        DataMode::Db => {
            #[cfg(feature = "db")]
            {
                // Validate that every source has a connection URL BEFORE fetching or rendering.
                let resolver = datasource::Resolver::build(report)?;
                let selection = report
                    .data_definition
                    .record_selection
                    .as_ref()
                    .map(|f| f.0.as_str());
                // SQL Expression fields selected into the query; parameter values
                // bound into the pushed-down WHERE.
                let sql_exprs: Vec<(String, String)> = report
                    .data_definition
                    .sql_expression_fields()
                    .map(|(f, x)| (f.name.clone(), x.text.clone()))
                    .collect();
                let inputs = datasource::FetchInputs {
                    selection,
                    sql_exprs: &sql_exprs,
                    params: parameters,
                };
                let source = datasource::fetch_scope(
                    report,
                    &inputs,
                    &resolver,
                    log,
                    Some(&datasource::scope_comment(&report_label, "main")),
                )?;
                Ok(ResolvedRows {
                    source,
                    xml_dataset: None,
                    json_dataset: None,
                    resolver: Some(resolver),
                    report_label,
                })
            }
            #[cfg(not(feature = "db"))]
            {
                Err(RenderError::Datasource(
                    "--db requested, but this build has no database drivers compiled in \
                            (rebuild with --features db-postgres, db-sqlite and/or db-mssql)"
                        .to_string(),
                ))
            }
        }
        DataMode::Xml { path, xsd, table } => {
            let xml = std::fs::read_to_string(path)
                .map_err(|e| RenderError::Io(format!("reading XML dataset {path:?}"), e))?;
            let ds = match xsd {
                Some(xsd_path) => {
                    let xsd_str = std::fs::read_to_string(xsd_path).map_err(|e| {
                        RenderError::Io(format!("reading XSD schema {xsd_path:?}"), e)
                    })?;
                    rpt_db_xml::XmlDataSet::parse_with_xsd(&xml, &xsd_str)
                        .map_err(|e| RenderError::Datasource(e.to_string()))?
                }
                None => rpt_db_xml::XmlDataSet::parse(&xml)
                    .map_err(|e| RenderError::Datasource(e.to_string()))?,
            };
            let src = if let Some(name) = table {
                ds.table(name).cloned().ok_or_else(|| {
                    RenderError::Datasource(format!(
                        "XML table {name:?} not found (available XML tables: {:?})",
                        ds.table_names()
                    ))
                })?
            } else if !report.database.tables.is_empty() {
                ds.source_for_report(report).map_err(|e| {
                    RenderError::Datasource(format!(
                        "{e} (available XML tables: {:?}; use --xml-table to select explicitly)",
                        ds.table_names()
                    ))
                })?
            } else {
                ds.table_names()
                    .first()
                    .and_then(|name| ds.table(name))
                    .cloned()
                    .ok_or_else(|| {
                        RenderError::Datasource("XML dataset contains no tables".to_string())
                    })?
            };
            let row_count = src.rows().len();
            log.info(
                Comp::Data,
                format!(
                    "datasource: XML dataset {path:?} ({} table(s), {row_count} row(s))",
                    ds.table_names().len()
                ),
            );
            Ok(ResolvedRows {
                source: Box::new(src),
                xml_dataset: Some(ds),
                json_dataset: None,
                #[cfg(feature = "db")]
                resolver: None,
                #[cfg(feature = "db")]
                report_label,
            })
        }
        DataMode::Json { path, table } => {
            let json = read_text_input("JSON dataset", path)?;
            let default_table = report
                .database
                .tables
                .first()
                .map(|t| {
                    if t.alias.is_empty() {
                        t.name.as_str()
                    } else {
                        t.alias.as_str()
                    }
                })
                .unwrap_or("data");
            let ds = rpt_db_json::JsonDataSet::parse_any(default_table, &json)
                .map_err(|e| RenderError::Datasource(e.to_string()))?;
            let src = if let Some(name) = table {
                ds.table(name).cloned().ok_or_else(|| {
                    RenderError::Datasource(format!(
                        "JSON table {name:?} not found (available JSON tables: {:?})",
                        ds.table_names()
                    ))
                })?
            } else if !report.database.tables.is_empty() {
                ds.source_for_report(report).map_err(|e| {
                    RenderError::Datasource(format!(
                        "{e} (available JSON tables: {:?}; use --json-table to select explicitly)",
                        ds.table_names()
                    ))
                })?
            } else {
                ds.table_names()
                    .first()
                    .and_then(|name| ds.table(name))
                    .cloned()
                    .ok_or_else(|| {
                        RenderError::Datasource("JSON dataset contains no tables".to_string())
                    })?
            };
            let row_count = src.rows().len();
            log.info(
                Comp::Data,
                format!(
                    "datasource: JSON dataset {path:?} ({} table(s), {row_count} row(s))",
                    ds.table_names().len()
                ),
            );
            Ok(ResolvedRows {
                source: Box::new(src),
                xml_dataset: None,
                json_dataset: Some(ds),
                #[cfg(feature = "db")]
                resolver: None,
                #[cfg(feature = "db")]
                report_label,
            })
        }
        DataMode::Csv { path, delimiter } => {
            let csv = read_text_input("CSV dataset", path)?;
            let opts = rpt_db_json::CsvSourceOptions {
                delimiter: *delimiter,
                ..Default::default()
            };
            let src = rpt_db_json::CsvRowSource::from_csv_for_report(report, &csv, &opts)
                .map_err(|e| RenderError::Datasource(e.to_string()))?;
            let row_count = src.rows().len();
            log.info(
                Comp::Data,
                format!("datasource: CSV dataset {path:?} ({row_count} row(s))"),
            );
            Ok(ResolvedRows {
                source: Box::new(src),
                xml_dataset: None,
                json_dataset: None,
                #[cfg(feature = "db")]
                resolver: None,
                #[cfg(feature = "db")]
                report_label,
            })
        }
        DataMode::Saved | DataMode::Auto => match &report.saved_data {
            Some(sd) => {
                log.info(Comp::Data, "datasource: embedded saved data");
                Ok(ResolvedRows {
                    source: Box::new(SavedDataSource::from_report(sd, report)),
                    xml_dataset: None,
                    json_dataset: None,
                    #[cfg(feature = "db")]
                    resolver: None,
                    #[cfg(feature = "db")]
                    report_label,
                })
            }
            None => {
                if matches!(cli.mode, DataMode::Saved) {
                    log.warn(
                        Comp::Data,
                        "--saved given, but the report has no saved data — rendering static \
                         bands only (no rows)",
                    );
                } else {
                    log.info(
                        Comp::Data,
                        "datasource: none — no database contacted and no SQL sent; the report \
                         has no saved data, so only static bands render. Pass --db to fetch \
                         live rows.",
                    );
                }
                Ok(ResolvedRows {
                    source: Box::new(EmptySource),
                    xml_dataset: None,
                    json_dataset: None,
                    #[cfg(feature = "db")]
                    resolver: None,
                    #[cfg(feature = "db")]
                    report_label,
                })
            }
        },
    }
}

/// Print the report's live data sources and the exact environment variable to set for each (keyed by
/// server), so running `--db` is unambiguous. Writes to stdout (this is the command's output).
fn list_sources(input: &str, report: &rpt_reader::model::Report) -> Result<(), RenderError> {
    let sources = datasource::credential_sources(&datasource::enumerate(report));
    if sources.is_empty() {
        println!("{input}: no live database sources (saved-data / field-definitions only).");
        return Ok(());
    }
    println!(
        "{input}: reads from {} data source(s). Set a connection URL for each in the environment:\n",
        sources.len()
    );
    for s in &sources {
        println!("  {}", s.describe());
        println!(
            "    export {}='postgres://user:pass@host:5432/dbname'",
            s.env_var()
        );
    }
    if sources.len() == 1 {
        println!("\n(a single-source report also accepts the generic RPT_DB_URL / DATABASE_URL.)");
    }
    println!("\nThen render with:  rpt-render {input} --db -o out.pdf");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(args: &[&str]) -> Cli {
        parse_args(args.iter().map(|s| s.to_string()))
            .expect("parse ok")
            .expect("not --help")
    }

    /// `--paper` names a size, case-insensitively, with or without the SDK's `Paper` prefix.
    #[test]
    fn paper_option_names_a_size() {
        use rpt_reader::model::PaperSize as P;
        assert_eq!(cli(&["r.rpt", "--paper", "A4"]).paper, Some(P::PaperA4));
        assert_eq!(
            cli(&["r.rpt", "--paper", "PaperLetter"]).paper,
            Some(P::PaperLetter)
        );
        assert_eq!(cli(&["r.rpt"]).paper, None);
        let err = parse_args(["r.rpt", "--paper", "b99"].iter().map(|s| s.to_string()))
            .err()
            .expect("an unknown size is rejected");
        assert!(err.contains("unknown size"), "{err}");
    }

    /// `--paper` sets the printable area to the paper less the report's own margins, keeping a
    /// landscape report landscape.
    #[test]
    fn paper_option_sets_the_printable_area() {
        use rpt_reader::model::{PageMargins, PaperOrientation, PaperSize as P, Report, Twips};
        let mut report = Report::default();
        report.print_options.margins = PageMargins {
            left: Twips(360),
            right: Twips(360),
            top: Twips(360),
            bottom: Twips(360),
        };
        let portrait = with_paper(&report, P::PaperA4);
        assert_eq!(portrait.print_options.paper_size, P::PaperA4);
        assert_eq!(portrait.print_options.content_width, Twips(11906 - 720));
        assert_eq!(portrait.print_options.content_height, Twips(16838 - 720));

        report.print_options.paper_orientation = PaperOrientation::Landscape;
        let landscape = with_paper(&report, P::PaperA4);
        assert_eq!(landscape.print_options.content_width, Twips(16838 - 720));
        assert_eq!(landscape.print_options.content_height, Twips(11906 - 720));
    }

    /// `--selection` is checked as Crystal syntax when the command line is parsed.
    #[test]
    fn selection_option_must_be_a_valid_formula() {
        assert_eq!(
            cli(&["r.rpt", "--selection", " {t.x} = 1 and {t.y} <> 0 "])
                .selection
                .as_deref(),
            Some("{t.x} = 1 and {t.y} <> 0")
        );
        assert_eq!(cli(&["r.rpt"]).selection, None);
        for bad in ["", "   ", "{t.x} = ("] {
            let args = ["r.rpt", "--selection", bad];
            assert!(
                parse_args(args.iter().map(|s| s.to_string())).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    /// The selection stands alone on a report with none, and is ANDed onto one that has its own.
    #[test]
    fn selection_is_anded_with_the_reports_own() {
        use rpt_reader::model::{Formula, Report};
        let mut report = Report::default();
        let alone = with_selection(&report, "{t.x} = 1");
        assert_eq!(
            alone.data_definition.record_selection,
            Some(Formula("{t.x} = 1".into()))
        );
        report.data_definition.record_selection = Some(Formula("{t.y} > 5".into()));
        let both = with_selection(&report, "{t.x} = 1");
        assert_eq!(
            both.data_definition.record_selection,
            Some(Formula("({t.y} > 5) and ({t.x} = 1)".into()))
        );
        // Embedded saved data is filtered by the saved-data selection instead, so it gets it too.
        assert_eq!(
            both.data_definition.saved_data_filter,
            Some(Formula("{t.x} = 1".into()))
        );
        // The original report is untouched.
        assert_eq!(
            report.data_definition.record_selection,
            Some(Formula("{t.y} > 5".into()))
        );
    }

    /// `--version` reports the version the binary was compiled from, and the `--help` header carries
    /// the same string — one source (`[workspace.package] version`), so a release tag can be checked
    /// against the manifest instead of against hand-written text.
    #[test]
    fn version_comes_from_the_manifest() {
        assert_eq!(VERSION, format!("rpt-render {}", env!("CARGO_PKG_VERSION")));
        assert!(
            USAGE.starts_with(VERSION),
            "{:?}",
            USAGE.lines().next().unwrap_or_default()
        );
        for flag in ["-V", "--version"] {
            let parsed = parse_args([flag.to_string()].into_iter()).expect("parse ok");
            assert!(parsed.is_none(), "{flag} must not produce a render");
        }
    }

    /// `-o` selects the destination and infers known output formats when `--format` is omitted;
    /// `-`/omitted writes to stdout, and unrecognized extensions default to PDF.
    #[test]
    fn resolve_output_destination_and_extension_inference() {
        use output::OutputFormat as F;
        let out = |args: &[&str]| resolve_output(&cli(args)).expect("resolves");
        assert!(matches!(out(&["r.rpt"]), (Dest::Stdout, F::Pdf)));
        assert!(matches!(out(&["r.rpt", "-o", "-"]), (Dest::Stdout, F::Pdf)));
        for (path, expected_fmt) in [
            ("out.pdf", F::Pdf),
            ("out.PDF", F::Pdf),
            ("noext", F::Pdf),
            ("report.dat", F::Pdf),
            ("out.svg", F::Svg),
            ("out.html", F::Html),
            ("out.htm", F::Html),
            ("out.csv", F::Csv),
            ("out.tsv", F::Tsv),
            ("out.json", F::JsonRows),
            ("out.xlsx", F::Xlsx),
        ] {
            match out(&["r.rpt", "-o", path]) {
                (Dest::File(p), fmt) => {
                    assert_eq!(p, path);
                    assert_eq!(fmt, expected_fmt, "{path}");
                }
                (Dest::Stdout, _) => panic!("expected a file destination for {path}"),
            }
        }
    }

    /// `.png` is refused because raster PNG output is not emitted.
    #[test]
    fn resolve_output_rejects_png_extension() {
        let err = parse_args(["r.rpt", "-o", "out.png"].iter().map(|s| s.to_string()))
            .err()
            .expect("png extension must not silently receive PDF");
        assert!(err.contains("out.png") && err.contains("PNG"), "{err}");
    }

    /// `-f`/`--format`, `--page`, and `--data-only` parse cleanly and reject incompatible
    /// combinations up front.
    #[test]
    fn format_page_and_data_only_flags_validate() {
        use output::OutputFormat as F;
        for (arg, expected) in [
            ("pdf", F::Pdf),
            ("svg", F::Svg),
            ("html", F::Html),
            ("csv", F::Csv),
            ("tsv", F::Tsv),
            ("json-rows", F::JsonRows),
            ("xlsx", F::Xlsx),
        ] {
            let parsed = cli(&["r.rpt", "--format", arg]);
            assert_eq!(parsed.format, Some(expected), "{arg}");
            let (_, eff) = resolve_output(&parsed).expect("resolves");
            assert_eq!(eff, expected, "{arg}");
        }

        // Explicit --format overrides the -o extension (e.g. writing SVG pages to a directory).
        let svg_dir = cli(&["r.rpt", "-f", "svg", "-o", "out_svgs"]);
        assert!(matches!(
            resolve_output(&svg_dir),
            Ok((Dest::File(_), F::Svg))
        ));

        assert_eq!(cli(&["r.rpt", "-f", "svg", "--page", "2"]).page, Some(2));
        assert!(cli(&["r.rpt", "-f", "xlsx", "--data-only"]).data_only);
        assert!(cli(&["r.rpt", "-o", "out.xlsx", "--data-only"]).data_only);

        // Incompatible combinations are rejected at parse time.
        for bad in [
            vec!["r.rpt", "--format", "png"],
            vec!["r.rpt", "--data-only"],
            vec!["r.rpt", "-f", "csv", "--data-only"],
            vec!["r.rpt", "--page", "1"],
            vec!["r.rpt", "-f", "svg", "--page", "0"],
            vec!["r.rpt", "-f", "csv", "--pdfa", "2b"],
            vec!["r.rpt", "-f", "html", "--pdfua"],
            vec!["r.rpt", "-f", "xlsx", "--tagged"],
        ] {
            assert!(
                parse_args(bad.iter().map(|s| s.to_string())).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    /// The bundled faces are the default and `--system-fonts` is the opt-in, so a plain invocation
    /// renders reproducibly and the host library is reachable but never implicit.
    #[test]
    fn system_fonts_flag_is_the_opt_in() {
        assert_eq!(
            cli(&["r.rpt"]).fonts(),
            rpt_render::FontSource::Bundled,
            "the default must not read the host's font library"
        );
        assert_eq!(
            cli(&["r.rpt", "--system-fonts"]).fonts(),
            rpt_render::FontSource::System
        );
        assert_eq!(
            cli(&["r.rpt", "--font-dir", "corp-fonts"]).fonts(),
            rpt_render::FontSource::Dir(std::path::PathBuf::from("corp-fonts"))
        );
        match parse_args(
            ["r.rpt", "--system-fonts", "--font-dir", "corp-fonts"]
                .into_iter()
                .map(String::from),
        ) {
            Err(conflict) => assert!(conflict.contains("mutually exclusive"), "{conflict}"),
            Ok(_) => panic!("--system-fonts and --font-dir must be mutually exclusive"),
        }
    }

    #[test]
    fn crystal_font_scale_flag_is_the_opt_in() {
        assert!(!cli(&["r.rpt"]).crystal_font_scale);
        assert!(cli(&["r.rpt", "--crystal-font-scale"]).crystal_font_scale);
        assert!(
            cli(&["r.rpt", "--crystal-font-scale"])
                .pdf_options(rpt_render::Semantics::default())
                .crystal_font_scale
        );
    }

    /// `--pdfa` takes the PDF/A part+level, case-insensitively and with the prefix people write out of
    /// habit, and maps it to the backend's conformance level.
    #[test]
    fn pdfa_flag_selects_the_level() {
        use rpt_render::Conformance;
        for (arg, level) in [
            ("1b", Conformance::PdfA1b),
            ("2b", Conformance::PdfA2b),
            ("3b", Conformance::PdfA3b),
            ("2B", Conformance::PdfA2b),
            ("PDF/A-3b", Conformance::PdfA3b),
        ] {
            assert_eq!(cli(&["r.rpt", "--pdfa", arg]).conformance, level, "{arg}");
        }
    }

    /// The accessible levels are reachable too, and each one turns tagging on — so `--pdfa 2a` is
    /// `2b` plus a structure tree rather than a differently-spelled `2b`.
    #[test]
    fn pdfa_selects_the_accessible_levels_and_they_imply_tagging() {
        use rpt_render::Conformance;
        for (arg, level) in [
            ("1a", Conformance::PdfA1a),
            ("2a", Conformance::PdfA2a),
            ("3a", Conformance::PdfA3a),
            ("PDF/A-2A", Conformance::PdfA2a),
        ] {
            let parsed = cli(&["r.rpt", "--pdfa", arg]);
            assert_eq!(parsed.conformance, level, "{arg}");
            assert!(parsed.tagged(), "{arg} cannot be claimed untagged");
        }
    }

    /// `--pdfua` is the accessibility standard proper, and it implies a structure tree.
    #[test]
    fn pdfua_selects_ua1_and_implies_tagging() {
        let parsed = cli(&["r.rpt", "--pdfua"]);
        assert_eq!(parsed.conformance, rpt_render::Conformance::PdfUa1);
        assert!(parsed.tagged());
        assert!(
            parsed.conformance.requires_title(),
            "PDF/UA-1 is the level that needs a title"
        );
    }

    /// A document is exported against one standard. Asking for two is rejected rather than resolved
    /// by argument order, which would write a claim the caller did not choose.
    #[test]
    fn pdfua_and_pdfa_are_mutually_exclusive() {
        for args in [
            vec!["r.rpt", "--pdfua", "--pdfa", "2b"],
            vec!["r.rpt", "--pdfa", "1a", "--pdfua"],
        ] {
            match parse_args(args.iter().map(|s| s.to_string())) {
                Err(err) => assert!(err.contains("--pdfua") && err.contains("--pdfa"), "{err}"),
                Ok(_) => panic!("two conformance claims must not parse: {args:?}"),
            }
        }
    }

    /// A level that is not a PDF/A part+level is rejected at parse time rather than accepted and
    /// quietly downgraded, and the message names the levels that do work.
    #[test]
    fn pdfa_rejects_a_level_it_cannot_honour() {
        for arg in ["4b", "yes", "ua1", ""] {
            let err = parse_pdfa(arg).expect_err("only the PDF/A levels are offered");
            assert!(
                ["1b", "2b", "3b", "1a", "2a", "3a"]
                    .iter()
                    .all(|l| err.contains(l)),
                "{err}"
            );
            assert!(
                err.contains("--pdfua"),
                "and PDF/UA has its own flag: {err}"
            );
        }
        // A missing value is an error, not a silently-defaulted level.
        match parse_args(["r.rpt", "--pdfa"].iter().map(|s| s.to_string())) {
            Err(err) => assert!(err.contains("--pdfa"), "{err}"),
            Ok(_) => panic!("--pdfa needs a value"),
        }
    }

    /// The ordinary render is untouched by conformance or tagging existing: with none of the output
    /// flags, the options handed to the backend are exactly its defaults, so the bytes are the ones
    /// the PDF baselines were blessed against.
    #[test]
    fn default_run_renders_with_the_backend_defaults() {
        let parsed = cli(&["r.rpt"]);
        assert_eq!(
            parsed.pdf_options(parsed.semantics(&rpt_reader::model::Report::default())),
            rpt_render::PdfOptions::default()
        );
        assert_eq!(parsed.conformance, rpt_render::Conformance::None);
        assert!(!parsed.tagged());
    }

    /// The flags compose, and neither run reads the host clock: `created` stays unset, so the backend
    /// writes no date for an ordinary render and the epoch for a conforming one.
    #[test]
    fn pdfa_composes_with_the_font_source_and_never_dates_from_the_clock() {
        let opts = cli(&["r.rpt", "--pdfa", "2b", "--system-fonts"])
            .pdf_options(rpt_render::Semantics::default());
        assert_eq!(opts.conformance, rpt_render::Conformance::PdfA2b);
        assert_eq!(opts.fonts, rpt_render::FontSource::System);
        assert_eq!(
            opts.created, None,
            "a render must not date itself from the host clock"
        );
    }

    /// `--tagged` is the opt-in for a structure tree with no conformance claim attached.
    #[test]
    fn tagged_claims_no_standard() {
        let parsed = cli(&["r.rpt", "--tagged"]);
        assert!(parsed.tagged());
        assert_eq!(parsed.conformance, rpt_render::Conformance::None);
        assert!(
            parsed.pdf_options(rpt_render::Semantics::default()).tagged,
            "the flag has to reach the backend on its own — no level implies it here"
        );
    }

    /// The report's own facts are read only for a tagged run, so an ordinary render's metadata (and
    /// therefore its bytes) does not move because a report happens to carry a summary title.
    #[test]
    fn report_semantics_are_read_only_for_a_tagged_run() {
        let report = titled_report();
        assert_eq!(
            cli(&["r.rpt"]).semantics(&report),
            rpt_render::Semantics::default(),
            "an untagged run must derive nothing"
        );
        let tagged = cli(&["r.rpt", "--tagged"]).semantics(&report);
        assert_eq!(tagged.title.as_deref(), Some("Quarterly Review"));
        assert_eq!(
            tagged.alt_text.get("Chart1").map(String::as_str),
            Some("Revenue by quarter")
        );
        assert_eq!(
            tagged.language, None,
            "no report states its language, so it is never derived"
        );
        assert_eq!(
            tagged.artifact_sections, None,
            "band classification comes from the document, not from here"
        );
    }

    /// What the caller typed wins over what the report states, and applies whether or not the run is
    /// tagged — an explicit flag is a request, not an inference.
    #[test]
    fn explicit_flags_override_the_report() {
        let report = titled_report();
        let parsed = cli(&[
            "r.rpt",
            "--pdfua",
            "--title",
            "Board pack",
            "--lang",
            "en-GB",
            "--alt",
            "Chart1=Revenue, four quarters",
        ]);
        let semantics = parsed.semantics(&report);
        assert_eq!(semantics.title.as_deref(), Some("Board pack"));
        assert_eq!(semantics.language.as_deref(), Some("en-GB"));
        assert_eq!(
            semantics.alt_text.get("Chart1").map(String::as_str),
            Some("Revenue, four quarters")
        );

        // Untagged, the same flags still apply — and nothing else appears beside them.
        let plain = cli(&["r.rpt", "--lang", "en-GB"]).semantics(&report);
        assert_eq!(plain.language.as_deref(), Some("en-GB"));
        assert_eq!(plain.title, None);
    }

    /// The CLI is a caller of the facade and nothing more: what it hands the backend is
    /// `semantics_of` plus the flags, so the command line and a library call agree by construction.
    #[test]
    fn cli_semantics_are_the_facade_plus_the_flags() {
        let report = titled_report();
        let expected = rpt_render::Semantics {
            language: Some("en-US".to_string()),
            ..rpt_render::semantics_of(&report)
        };
        assert_eq!(
            cli(&["r.rpt", "--pdfua", "--lang", "en-US"]).semantics(&report),
            expected
        );
    }

    /// `--alt Object=` with an empty text is the `alt=""` convention and must survive parsing: it is
    /// the caller saying the graphic is decorative, which is a different answer from saying nothing.
    #[test]
    fn alt_keeps_an_empty_description() {
        let parsed = cli(&["r.rpt", "--tagged", "--alt", "Picture1="]);
        assert_eq!(parsed.alt_text, vec![("Picture1".into(), String::new())]);
        assert_eq!(
            parsed
                .semantics(&titled_report())
                .alt_text
                .get("Picture1")
                .map(String::as_str),
            Some("")
        );
        // A value with no `=` is a mistake, not an empty description.
        match parse_args(["r.rpt", "--alt", "Picture1"].iter().map(|s| s.to_string())) {
            Err(err) => assert!(err.contains("--alt"), "{err}"),
            Ok(_) => panic!("--alt must be Object=Text"),
        }
    }

    /// A report stating a summary title and describing its chart through the stored `ToolTipText` —
    /// the two facts the facade derives.
    fn titled_report() -> rpt_reader::model::Report {
        use rpt_reader::model::{Area, ReportObject, ReportObjectKind, Section, SummaryInfo};
        let chart = ReportObject {
            name: "Chart1".to_string(),
            kind: ReportObjectKind::Chart(Box::default()),
            format: rpt_reader::model::ObjectFormat {
                tooltip_text: Some("Revenue by quarter".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut report = rpt_reader::model::Report {
            summary_info: SummaryInfo {
                title: "Quarterly Review".to_string(),
                ..Default::default()
            },
            ..Default::default()
        };
        report.report_definition.areas.push(Area {
            sections: vec![Section {
                objects: vec![chart],
                ..Default::default()
            }],
            ..Default::default()
        });
        report
    }

    /// Locale precedence through the extracted stage: an explicit `--locale` wins over the host
    /// environment, and its tag is normalized + mapped to the built-in render locale.
    #[test]
    fn resolve_locale_flag_wins_and_normalizes() {
        let log = Log::new(Level::Quiet);
        // `de_DE.UTF-8` normalizes to `de-DE` and maps to the de-DE built-in.
        assert_eq!(
            resolve_locale(&cli(&["r.rpt", "--locale", "de_DE.UTF-8"]), &log).tag,
            "de-DE"
        );
        // A tag outside the built-in table falls back to en-US formatting.
        assert_eq!(
            resolve_locale(&cli(&["r.rpt", "--locale", "xx-XX"]), &log).tag,
            "en-US"
        );
    }

    #[test]
    fn json_and_csv_flags_parse_and_enforce_dependencies() {
        assert!(matches!(
            cli(&["r.rpt", "--json", "rows.json"]).mode,
            DataMode::Json { ref path, table: None } if path == "rows.json"
        ));
        assert!(matches!(
            cli(&["r.rpt", "--json", "-", "--json-table", "Orders"]).mode,
            DataMode::Json { ref path, table: Some(ref t) } if path == "-" && t == "Orders"
        ));
        assert!(matches!(
            cli(&["r.rpt", "--csv", "rows.csv"]).mode,
            DataMode::Csv { ref path, delimiter: b',' } if path == "rows.csv"
        ));
        assert!(matches!(
            cli(&["r.rpt", "--csv", "rows.tsv", "--csv-delimiter", "tab"]).mode,
            DataMode::Csv { ref path, delimiter: b'\t' } if path == "rows.tsv"
        ));
        assert!(matches!(
            cli(&["r.rpt", "--csv", "rows.csv", "--csv-delimiter", ";"]).mode,
            DataMode::Csv {
                delimiter: b';',
                ..
            }
        ));
        for bad in [
            vec!["r.rpt", "--json-table", "Orders"],
            vec!["r.rpt", "--csv-delimiter", "tab"],
            vec!["r.rpt", "--json", "a.json", "--csv", "b.csv"],
            vec!["r.rpt", "--json", "a.json", "--db"],
            vec!["r.rpt", "--csv", "b.csv", "--saved"],
            vec!["r.rpt", "--csv", "b.csv", "--csv-delimiter", "multi"],
        ] {
            assert!(
                parse_args(bad.iter().map(|s| s.to_string())).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn image_dir_flag_parses_and_sandboxes_dynamic_image_paths() {
        assert_eq!(
            cli(&["r.rpt", "--image-dir", "./assets"]).image_dir,
            Some(std::path::PathBuf::from("./assets"))
        );

        let dir = std::env::temp_dir().join(format!("rpt-render-imgdir-{}", std::process::id()));
        let sub = dir.join("products");
        std::fs::create_dir_all(&sub).expect("create temp image dir");
        let img = sub.join("sku1.png");
        let bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        std::fs::write(&img, &bytes).expect("write test png");

        let resolver = DirImageResolver::new(&dir);
        use rpt_render::ImageResolver as _;
        assert_eq!(
            resolver.load("products/sku1.png").as_deref(),
            Some(&bytes[..])
        );
        // Basename fallback resolves legacy Windows paths when file is at root.
        let root_img = dir.join("logo.png");
        std::fs::write(&root_img, &bytes).expect("write root png");
        assert_eq!(
            resolver.load(r"C:\Legacy\Images\logo.png").as_deref(),
            Some(&bytes[..])
        );
        // Parent-dir traversal outside root is refused.
        assert!(resolver.load("../outside.png").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

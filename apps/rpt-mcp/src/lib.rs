//! Pure-Rust Model Context Protocol (MCP) server for Crystal Reports (`.rpt`) files.
//!
//! Built directly on the `rpt-forge` workspace crates (`rpt-reader`, `rpt-formula`, `rpt-query`,
//! `rpt-kdl`, `rpt-json`, and `rpt-render-*`), requiring **no SAP Crystal Reports runtime, no
//! Windows, and no .NET SDK**.
//!
//! # Capabilities
//!
//! - **Faceted inspection** (mtime-cached, recursive across arbitrarily nested subreports):
//!   `get_report_summary`, `get_report_structure`, `list_report_objects`, `get_data_sources`,
//!   `get_database_fields`, `get_sql`, `list_parameters`, `list_formulas`,
//!   `get_selection_formulas`, `get_grouping_and_sorting`, `get_subreports`, `get_saved_data`.
//! - **Cross-report search**: `search_reports` scans directories of `.rpt` files by SQL, formulas,
//!   database fields, text objects, parameters, or tables.
//! - **Formula validation & evaluation**: `check_formulas` statically checks every formula in a
//!   report; `eval_formula` parses and runs ad-hoc Crystal or Basic expressions with mock bindings.
//! - **Export & rendering**: `export_report` emits compact KDL or full JSON; `render_report`
//!   renders saved data or JSON/CSV/XML fixtures (files or inline mock rows) to PDF, SVG, HTML,
//!   CSV, TSV, JSON rows, or XLSX.
//! - **Safe metadata hygiene**: `anonymize_report` strips identifying authoring metadata into a
//!   new `.rpt` and immediately re-opens it to verify roundtrip integrity.

#![forbid(unsafe_code)]

pub mod cache;
pub mod protocol;
pub mod tools;

use std::io::{self, BufReader};

pub use cache::{CachedReport, ReportCache, ToolError};
pub use protocol::{McpServer, DEFAULT_PROTOCOL_VERSION, SUPPORTED_PROTOCOL_VERSIONS};

/// Run the MCP server over process stdin/stdout (newline-delimited JSON-RPC 2.0) until EOF.
///
/// # Errors
///
/// Returns an [`io::Error`] if reading from stdin or writing to stdout fails.
pub fn run_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut server = McpServer::new();
    server.serve(BufReader::new(stdin.lock()), stdout.lock())
}

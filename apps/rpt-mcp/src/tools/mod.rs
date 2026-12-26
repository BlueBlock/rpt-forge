//! Tool registry, JSON Schemas, MCP annotations, and dispatch for `rpt-mcp`.

mod export;
mod formulas;
mod inspect;
mod migrate;
mod search;

use serde::Serialize;
use serde_json::{json, Value};

use crate::cache::{ReportCache, ToolError};

/// Error produced when dispatching an MCP `tools/call` invocation.
#[derive(Debug)]
pub enum ToolDispatchError {
    /// The requested tool name is not registered (maps to JSON-RPC `-32602`).
    UnknownTool(String),
    /// The tool ran and reported a user-facing error (maps to MCP `isError: true`).
    Tool(ToolError),
}

impl From<ToolError> for ToolDispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

/// MCP `ToolAnnotations` metadata describing side effects and idempotence.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAnnotations {
    /// Tool does not modify local or external state.
    pub read_only_hint: bool,
    /// Tool may perform destructive updates (always `false` here).
    pub destructive_hint: bool,
    /// Calling the tool repeatedly with the same arguments has the same effect.
    pub idempotent_hint: bool,
    /// Tool interacts with open-world external services (always `false` here — pure local files).
    pub open_world_hint: bool,
}

const READ_ONLY: ToolAnnotations = ToolAnnotations {
    read_only_hint: true,
    destructive_hint: false,
    idempotent_hint: true,
    open_world_hint: false,
};

const WRITE_FILE: ToolAnnotations = ToolAnnotations {
    read_only_hint: false,
    destructive_hint: false,
    idempotent_hint: true,
    open_world_hint: false,
};

/// One MCP tool descriptor returned by `tools/list`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    /// Unique tool name.
    pub name: &'static str,
    /// Concise description for MCP clients and LLMs.
    pub description: &'static str,
    /// JSON Schema for the tool's `arguments` object.
    pub input_schema: Value,
    /// Behavioral hints for MCP clients.
    pub annotations: ToolAnnotations,
}

fn path_prop() -> Value {
    json!({
        "type": "string",
        "description": "Path to a Crystal Reports .rpt file or open-format .rpt.kdl file."
    })
}

/// Return the complete list of MCP tools exposed by `rpt-mcp`.
pub fn list_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "get_report_summary",
            description: "High-level overview of a .rpt file: Crystal version, summary info, page/margin geometry, saved-data status, decode coverage, and counts of sections, objects, tables, commands, parameters, formulas, groups, alerts, custom functions, and subreports.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_report_structure",
            description: "Area and section layout (Report Header, Page Header, Group Header, Details, …) with height in twips, suppression/pagination flags, object counts by kind, and conditional-format formula names, recursively across subreports.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "list_report_objects",
            description: "List objects in a report (FieldObject, TextObject, FieldHeadingObject, SubreportObject, ChartObject, CrossTabObject, PictureObject, BoxObject, LineObject, …) with bounds, text, bound fields, and optional `section` or `kind` filters.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "section": {
                        "type": "string",
                        "description": "Optional exact section name filter (case-insensitive), e.g. `DetailSection1`."
                    },
                    "kind": {
                        "type": "string",
                        "description": "Optional object kind filter (case-insensitive), e.g. `FieldObject`, `TextObject`, `SubreportObject`, `ChartObject`, `CrossTabObject`."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_data_sources",
            description: "Tables, connection metadata (server, database, driver, user — never passwords), and table join links (join kind, operator, paired columns) recursively across subreports.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_database_fields",
            description: "Database columns (name, type, byte length, description) of the tables referenced by the report, optionally filtered by table name or alias.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "table": {
                        "type": "string",
                        "description": "Optional table name or alias filter (case-insensitive exact match)."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_sql",
            description: "All SQL statements the report can issue without connecting to a database: the engine-generated join SELECT (with record-selection WHERE push-down), verbatim Add Command SQL queries, and SQL Expression fields, recursively across subreports.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "dialect": {
                        "type": "string",
                        "enum": ["postgres", "mssql", "db2", "oracle", "sqlite", "mysql", "odbc"],
                        "description": "SQL dialect for the generated join SELECT (default: `postgres`)."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "list_parameters",
            description: "Report and stored-procedure parameter definitions: name, value kind, prompt text, multi-value/optional/null flags, prompt group, and default/current/initial values.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "list_formulas",
            description: "Formula fields, SQL expression fields, running totals, summary fields, custom functions, and report alerts, with an optional case-insensitive `name` substring filter.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "name": {
                        "type": "string",
                        "description": "Optional case-insensitive substring filter on formula/field name."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_selection_formulas",
            description: "Record selection formula, group selection formula, saved-data filter formula, and conditional formatting formulas attached to sections, objects, borders, and font colors.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_grouping_and_sorting",
            description: "Group definitions (condition field, sort direction, date/time grouping period, Top/Bottom N, hierarchical grouping) and record sort fields.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_subreports",
            description: "Recursive tree of subreports (at any nesting depth) with main-to-subreport field/parameter link wiring, tables, commands, parameters, and formulas.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop()
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "get_saved_data",
            description: "Inspect the cached result-set schema and paginated saved-data rows embedded inside a .rpt file (no database required).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "0-based starting row index (default: 0)."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum rows to return (default: 50, max: 500)."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "search_reports",
            description: "Recursively search all .rpt files under a directory for a case-insensitive query across SQL commands/expressions, formulas, database fields, text objects, parameters, and tables.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "dir": {
                        "type": "string",
                        "description": "Directory to search recursively for .rpt files."
                    },
                    "query": {
                        "type": "string",
                        "description": "Case-insensitive substring to search for."
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["all", "sql", "formulas", "fields", "text", "parameters", "tables"],
                        "description": "Restrict search to one category (default: `all`)."
                    },
                    "maxResults": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum matching hits to return across all files (default: 100, max: 500)."
                    }
                },
                "required": ["dir", "query"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "check_formulas",
            description: "Statically parse and semantically validate every formula in a .rpt (formula fields, selection formulas, alerts, and section/object/border/font-color conditional formulas) across main and all subreports.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "includeSource": {
                        "type": "boolean",
                        "description": "Include each formula's source text in the output (default: false)."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "eval_formula",
            description: "Parse, validate, and evaluate an ad-hoc Crystal or Basic syntax formula expression using rpt-formula, with optional mock field, parameter, and formula values.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "formula": {
                        "type": "string",
                        "description": "Crystal or Basic formula body to evaluate."
                    },
                    "syntax": {
                        "type": "string",
                        "enum": ["crystal", "basic"],
                        "description": "Formula dialect (default: `crystal`)."
                    },
                    "fields": {
                        "type": "object",
                        "description": "Optional map of `{table.field}` (or `table.field`) names to JSON values (use `#YYYY-MM-DD#` strings for date literals)."
                    },
                    "parameters": {
                        "type": "object",
                        "description": "Optional map of `{?Param}` (or `Param`) names to JSON values."
                    },
                    "formulas": {
                        "type": "object",
                        "description": "Optional map of `{@Formula}` (or `Formula`) names to JSON values."
                    }
                },
                "required": ["formula"]
            }),
            annotations: READ_ONLY,
        },
        ToolDefinition {
            name: "export_report",
            description: "Export a .rpt report definition as compact human-readable KDL (`kdl`, default) or exhaustive decoded JSON (`json`), returned inline or saved to an `out` path.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "format": {
                        "type": "string",
                        "enum": ["kdl", "json"],
                        "description": "Export format (default: `kdl`)."
                    },
                    "out": {
                        "type": "string",
                        "description": "Optional destination file path. When omitted, content is returned inline."
                    },
                    "maxChars": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Maximum characters returned inline when `out` is omitted (default: 131072)."
                    }
                },
                "required": ["path"]
            }),
            annotations: WRITE_FILE,
        },
        ToolDefinition {
            name: "render_report",
            description: "Render a .rpt or .rpt.kdl file (using embedded saved data by default, or optional JSON/CSV/XML fixture files or inline mock rows, with parameter overrides and locale) to `pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, or `xlsx`. Binary formats (`pdf`, `xlsx`) require `out`; text formats can return inline or write to `out`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "format": {
                        "type": "string",
                        "enum": ["pdf", "svg", "html", "csv", "tsv", "json-rows", "xlsx"],
                        "description": "Output render format (default: `csv`)."
                    },
                    "out": {
                        "type": "string",
                        "description": "Output file path (or directory for multi-page `svg`). Required for `pdf` and `xlsx`."
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "1-based page number to render when `format` is `svg`."
                    },
                    "params": {
                        "type": "object",
                        "description": "Optional map of report parameter names to JSON values."
                    },
                    "locale": {
                        "type": "string",
                        "description": "Optional BCP 47 locale tag for number/date formatting (e.g. `en-US`, `de-DE`)."
                    },
                    "jsonPath": {
                        "type": "string",
                        "description": "Optional path to a JSON fixture file (top-level array of row objects or multi-table `{\"Table\": [...]}` object). Mutually exclusive with `jsonData`, `csvPath`, `csvData`, and `xmlPath`."
                    },
                    "jsonData": {
                        "type": ["array", "object"],
                        "description": "Optional inline JSON fixture rows (array of row objects or multi-table `{\"Table\": [...]}` object) for testing data-less reports without writing a temp file."
                    },
                    "jsonTable": {
                        "type": "string",
                        "description": "Optional table name to select from a multi-table `jsonPath` / `jsonData` dataset (overrides QESession join/table resolution)."
                    },
                    "csvPath": {
                        "type": "string",
                        "description": "Optional path to an RFC 4180 CSV/TSV fixture file."
                    },
                    "csvData": {
                        "type": "string",
                        "description": "Optional inline RFC 4180 CSV/TSV text for testing data-less reports without writing a temp file."
                    },
                    "csvDelimiter": {
                        "type": "string",
                        "description": "Optional field delimiter for `csvPath` / `csvData` (default `,`; accepts `tab`, `comma`, `semicolon`, `pipe`, or a single ASCII character)."
                    },
                    "xmlPath": {
                        "type": "string",
                        "description": "Optional path to an XML / ADO.NET DataSet fixture file."
                    },
                    "xmlTable": {
                        "type": "string",
                        "description": "Optional table name to select from `xmlPath` (overrides QESession join/table resolution)."
                    },
                    "xsdPath": {
                        "type": "string",
                        "description": "Optional standalone `.xsd` schema file augmenting/overriding `xmlPath` column types."
                    },
                    "fontDir": {
                        "type": "string",
                        "description": "Optional directory of `.ttf`/`.otf` font files to load with priority over the bundled fallback (useful for corporate-font PDF parity in containers)."
                    },
                    "imageDir": {
                        "type": "string",
                        "description": "Optional sandboxed directory for resolving dynamic `PictureObject.location_formula` graphic paths (falls back to basename lookup for legacy Windows paths)."
                    },
                    "dataOnly": {
                        "type": "boolean",
                        "description": "For `xlsx`, emit raw unstyled data cells instead of formatted cells (default: false)."
                    },
                    "maxChars": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Maximum characters returned inline for text formats when `out` is omitted (default: 131072)."
                    }
                },
                "required": ["path"]
            }),
            annotations: WRITE_FILE,
        },
        ToolDefinition {
            name: "anonymize_report",
            description: "Remove personally identifying authoring metadata (author, last saver, subreport import directory prefixes) into a new .rpt file, and immediately re-open the output .rpt to verify roundtrip integrity. Supports `dryRun: true`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "out": {
                        "type": "string",
                        "description": "Destination .rpt path (required unless `dryRun` is true)."
                    },
                    "dryRun": {
                        "type": "boolean",
                        "description": "Report what would be removed without writing a file (default: false)."
                    }
                },
                "required": ["path"]
            }),
            annotations: WRITE_FILE,
        },
        ToolDefinition {
            name: "get_migration_brief",
            description: "Single-call structured migration specification for a .rpt or .rpt.kdl report (and all nested subreports): tables, joins, generated SQL, Add Command SQL, parameters, validated formulas, conditional-formatting & custom-function bodies, summaries, running totals, groups/sorts, layout inventory, charts, cross-tabs + measures, maps, dynamic picture location formulas, subreport link wiring, and an explicit `migrationRisks` risk summary.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": path_prop(),
                    "dialect": {
                        "type": "string",
                        "enum": ["postgres", "mssql", "db2", "oracle", "sqlite", "mysql", "odbc"],
                        "description": "SQL dialect for generated query preview (default: `postgres`)."
                    }
                },
                "required": ["path"]
            }),
            annotations: READ_ONLY,
        },
    ]
}

/// Dispatch one MCP tool call by name.
///
/// # Errors
///
/// Returns [`ToolDispatchError::UnknownTool`] if `name` is not registered, or
/// [`ToolDispatchError::Tool`] if the tool rejects its arguments or fails to read/render/write.
pub fn call_tool(
    name: &str,
    arguments: Value,
    cache: &mut ReportCache,
) -> Result<Value, ToolDispatchError> {
    match name {
        "get_report_summary" => Ok(inspect::get_report_summary(&arguments, cache)?),
        "get_report_structure" => Ok(inspect::get_report_structure(&arguments, cache)?),
        "list_report_objects" => Ok(inspect::list_report_objects(&arguments, cache)?),
        "get_data_sources" => Ok(inspect::get_data_sources(&arguments, cache)?),
        "get_database_fields" => Ok(inspect::get_database_fields(&arguments, cache)?),
        "get_sql" => Ok(inspect::get_sql(&arguments, cache)?),
        "list_parameters" => Ok(inspect::list_parameters(&arguments, cache)?),
        "list_formulas" => Ok(inspect::list_formulas(&arguments, cache)?),
        "get_selection_formulas" => Ok(inspect::get_selection_formulas(&arguments, cache)?),
        "get_grouping_and_sorting" => Ok(inspect::get_grouping_and_sorting(&arguments, cache)?),
        "get_subreports" => Ok(inspect::get_subreports(&arguments, cache)?),
        "get_saved_data" => Ok(inspect::get_saved_data(&arguments, cache)?),
        "search_reports" => Ok(search::search_reports(&arguments, cache)?),
        "check_formulas" => Ok(formulas::check_formulas(&arguments, cache)?),
        "eval_formula" => Ok(formulas::eval_formula(&arguments)?),
        "export_report" => Ok(export::export_report(&arguments, cache)?),
        "render_report" => Ok(export::render_report(&arguments, cache)?),
        "anonymize_report" => Ok(export::anonymize_report(&arguments, cache)?),
        "get_migration_brief" => Ok(migrate::get_migration_brief(&arguments, cache)?),
        other => Err(ToolDispatchError::UnknownTool(other.to_string())),
    }
}

/// Extract a required string argument from a tool's `arguments` JSON object.
pub(crate) fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::msg(format!("missing required string argument `{key}`")))
}

/// Extract an optional string argument, rejecting non-string non-null values.
pub(crate) fn opt_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ToolError::msg(format!("argument `{key}` must be a string"))),
    }
}

/// Extract an optional boolean argument, rejecting non-boolean non-null values.
pub(crate) fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(ToolError::msg(format!(
            "argument `{key}` must be a boolean"
        ))),
    }
}

/// Extract an optional non-negative integer argument, rejecting invalid types.
pub(crate) fn opt_usize(args: &Value, key: &str) -> Result<Option<usize>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| {
                ToolError::msg(format!("argument `{key}` must be a non-negative integer"))
            }),
    }
}

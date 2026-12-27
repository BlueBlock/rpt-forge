//! Pure-Rust implementation backing the WebAssembly / JavaScript API.
//!
//! Kept free of `wasm-bindgen` types and `unsafe` code so every entrypoint can be unit-tested
//! natively via `cargo test -p rpt-wasm` as well as in Node.js / browsers via `wasm32`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Cursor;

use rpt_data::{
    build_dataset_opts, normalize_param_name, CollectingSink, DatasetOptions, EmptySource,
    Parameters, RowSource, SavedDataSource, ScopeData,
};
use rpt_db_json::{CsvRowSource, CsvSourceOptions, JsonDataSet};
use rpt_db_xml::XmlDataSet;
use rpt_formula::eval::{Date, Time, Value as FormulaValue};
use rpt_model::{FieldKindData, Formula, PaperOrientation, Report};
use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::{error_chain, Rpt};
use rpt_render::{
    render_with, DateTimeSpecials, FontSource, Locale, PdfOptions, RenderOptions, RenderSource,
    UflRegistry,
};
use rpt_render_csv::{render_document_csv, render_document_json, CsvOptions, JsonOptions};
use rpt_render_pdf::try_render_document;
use rpt_render_svg::{
    render_document_html, render_document_svg, render_page_svg, HtmlOptions, SvgOptions,
};
use rpt_render_xlsx::{render_document_xlsx, XlsxMode, XlsxOptions};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Options accepted by [`render_rpt`] and [`render_kdl`] as a camelCase JSON object.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WasmRenderOptions {
    /// Output format: `"pdf"` (default), `"svg"`, `"html"`, `"csv"`, `"tsv"`, `"json-rows"`, or
    /// `"xlsx"`.
    #[serde(default)]
    pub format: Option<String>,
    /// Inline JSON rows (`[{...}]`) or multi-table object (`{"Table": [{...}]}`).
    #[serde(default)]
    pub json_data: Option<serde_json::Value>,
    /// Table name inside a multi-table `jsonData` object.
    #[serde(default)]
    pub json_table: Option<String>,
    /// Inline CSV/TSV text.
    #[serde(default)]
    pub csv_data: Option<String>,
    /// Optional CSV delimiter (`","`, `"\t"`, `"tab"`, `"semicolon"`, `"pipe"`, or single ASCII
    /// character).
    #[serde(default)]
    pub csv_delimiter: Option<String>,
    /// Inline XML or ADO.NET DataSet text.
    #[serde(default)]
    pub xml_data: Option<String>,
    /// Optional standalone XSD schema text paired with `xmlData`.
    #[serde(default)]
    pub xsd_data: Option<String>,
    /// Table name inside a multi-table `xmlData` document.
    #[serde(default)]
    pub xml_table: Option<String>,
    /// Report parameter values keyed by parameter name (`{"Param": value}`).
    #[serde(default)]
    pub params: BTreeMap<String, serde_json::Value>,
    /// Optional Crystal-syntax record-selection formula ANDed onto the report's own.
    #[serde(default)]
    pub selection: Option<String>,
    /// Optional BCP-47 locale tag (defaults to `"en-US"`).
    #[serde(default)]
    pub locale: Option<String>,
    /// Optional 1-based page range spec (`"1-5"`, `"1,3,7-"`, `"-4"`).
    #[serde(default)]
    pub pages: Option<String>,
    /// Optional single 1-based page number for `svg` output (defaults to page 1 when omitted).
    #[serde(default)]
    pub page: Option<usize>,
    /// Case-insensitive font family alias map (`{"Calibri": "Liberation Sans"}`).
    #[serde(default)]
    pub font_map: BTreeMap<String, String>,
    /// Optional UFL shim pack (`"common"` enables `SpellNumber`, `BarcodeC39`, `BarcodeC128`,
    /// `UflFormatPhone`, `UflSlugify`).
    #[serde(default)]
    pub ufl_pack: Option<String>,
    /// For `xlsx` output, emit raw unstyled data cells (`XlsxMode::DataOnly`).
    #[serde(default)]
    pub data_only: bool,
    /// Optional Unix timestamp in seconds for deterministic `CurrentDate`/`PrintDate` specials.
    #[serde(default)]
    pub as_of_unix: Option<i64>,
}

/// One diagnostic emitted during data evaluation or page layout.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WasmDiagnostic {
    /// Diagnostic severity (`"Warning"`, `"Error"`, etc.).
    pub severity: String,
    /// Diagnostic category.
    pub kind: String,
    /// Human-readable message.
    pub message: String,
    /// Optional formula/object source label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// One triggered report alert captured during formatting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WasmAlert {
    /// Alert display name.
    pub name: String,
    /// Resolved message text.
    pub message: String,
    /// 1-based print-order record numbers where the alert triggered.
    pub record_numbers: Vec<i64>,
}

/// Result returned by [`render_rpt`] and [`render_kdl`].
#[derive(Debug, Clone)]
pub struct WasmRenderResult {
    /// Rendered document bytes (binary for `pdf`/`xlsx`; UTF-8 for `svg`/`html`/`csv`/`tsv`/`json-rows`).
    pub bytes: Vec<u8>,
    /// Canonical output format label.
    pub format: String,
    /// Number of rendered pages (after any `pages` slice).
    pub page_count: usize,
    /// Number of selected rows fed into layout.
    pub row_count: usize,
    /// Diagnostics produced during data evaluation and layout.
    pub diagnostics: Vec<WasmDiagnostic>,
    /// Triggered report alerts.
    pub alerts: Vec<WasmAlert>,
}

impl WasmRenderResult {
    /// Serialize the non-byte metadata (`format`, `pageCount`, `rowCount`, `diagnostics`, `alerts`)
    /// as a JSON string.
    ///
    /// # Errors
    ///
    /// Returns an error string if JSON serialization fails.
    pub fn metadata_json(&self) -> Result<String, String> {
        serde_json::to_string(&json!({
            "format": self.format,
            "pageCount": self.page_count,
            "rowCount": self.row_count,
            "diagnostics": self.diagnostics,
            "alerts": self.alerts,
        }))
        .map_err(|e| format!("serializing render metadata: {e}"))
    }
}

/// Decode a binary `.rpt` buffer and return a structured JSON overview.
///
/// # Errors
///
/// Returns a descriptive error string if `bytes` is not a valid `.rpt` file or JSON serialization
/// fails.
pub fn inspect_rpt(bytes: &[u8]) -> Result<String, String> {
    let rpt = Rpt::read(Cursor::new(bytes)).map_err(|e| error_chain(&e))?;
    let cov = rpt.decode_coverage();
    let total_records: usize = cov.streams.iter().map(|s| s.tree_records).sum();
    let unknown_records: usize = cov.streams.iter().map(|s| s.unknown_records).sum();
    let known_records = total_records.saturating_sub(unknown_records);
    let decode_ratio = if total_records == 0 {
        1.0
    } else {
        known_records as f64 / total_records as f64
    };
    let overview = build_overview(
        rpt.report(),
        Some(json!({
            "streams": cov.streams.len(),
            "knownRecords": known_records,
            "unknownRecords": unknown_records,
            "totalRecords": total_records,
            "decodeRatio": decode_ratio,
            "savedDataStatus": format!("{:?}", cov.saved_data),
        })),
    );
    serde_json::to_string_pretty(&overview).map_err(|e| format!("serializing overview: {e}"))
}

/// Parse a `.rpt.kdl` document string and return the same structured JSON overview.
///
/// # Errors
///
/// Returns a descriptive error string if `kdl` fails to parse or JSON serialization fails.
pub fn inspect_kdl(kdl: &str) -> Result<String, String> {
    let report = rpt_kdl::from_kdl_str(kdl).map_err(|e| format!("parsing KDL report: {e}"))?;
    let overview = build_overview(&report, None);
    serde_json::to_string_pretty(&overview).map_err(|e| format!("serializing overview: {e}"))
}

/// Convert a binary `.rpt` buffer into canonical `.rpt.kdl` source text.
///
/// # Errors
///
/// Returns a descriptive error string if `bytes` cannot be decoded as `.rpt`.
pub fn rpt_to_kdl(bytes: &[u8]) -> Result<String, String> {
    let rpt = Rpt::read(Cursor::new(bytes)).map_err(|e| error_chain(&e))?;
    Ok(rpt_kdl::to_kdl_string(rpt.report()))
}

/// Decode a binary `.rpt` buffer and serialize its full [`Report`] model as deterministic JSON.
///
/// # Errors
///
/// Returns a descriptive error string if `bytes` cannot be decoded or serialized.
pub fn rpt_to_json(bytes: &[u8]) -> Result<String, String> {
    let rpt = Rpt::read(Cursor::new(bytes)).map_err(|e| error_chain(&e))?;
    serde_json::to_string_pretty(rpt.report()).map_err(|e| format!("serializing report JSON: {e}"))
}

/// Parse a `.rpt.kdl` document and serialize its [`Report`] model as deterministic JSON.
///
/// # Errors
///
/// Returns a descriptive error string if `kdl` fails to parse or serialize.
pub fn kdl_to_json(kdl: &str) -> Result<String, String> {
    let report = rpt_kdl::from_kdl_str(kdl).map_err(|e| format!("parsing KDL report: {e}"))?;
    serde_json::to_string_pretty(&report).map_err(|e| format!("serializing report JSON: {e}"))
}

/// Decode and render a binary `.rpt` buffer using optional JSON render options.
///
/// # Errors
///
/// Returns a descriptive error string if decoding, option parsing, dataset parsing, or output
/// rendering fails.
pub fn render_rpt(bytes: &[u8], options_json: Option<&str>) -> Result<WasmRenderResult, String> {
    let rpt = Rpt::read(Cursor::new(bytes)).map_err(|e| error_chain(&e))?;
    let opts = parse_options(options_json)?;
    render_report(rpt.report(), &opts)
}

/// Parse and render a `.rpt.kdl` string using optional JSON render options.
///
/// # Errors
///
/// Returns a descriptive error string if KDL parsing, option parsing, dataset parsing, or output
/// rendering fails.
pub fn render_kdl(kdl: &str, options_json: Option<&str>) -> Result<WasmRenderResult, String> {
    let report = rpt_kdl::from_kdl_str(kdl).map_err(|e| format!("parsing KDL report: {e}"))?;
    let opts = parse_options(options_json)?;
    render_report(&report, &opts)
}

fn parse_options(options_json: Option<&str>) -> Result<WasmRenderOptions, String> {
    match options_json {
        None => Ok(WasmRenderOptions::default()),
        Some(raw) if raw.trim().is_empty() => Ok(WasmRenderOptions::default()),
        Some(raw) => {
            serde_json::from_str(raw).map_err(|e| format!("invalid render options JSON: {e}"))
        }
    }
}

fn build_overview(report: &Report, coverage: Option<serde_json::Value>) -> serde_json::Value {
    let dd = &report.data_definition;
    let db = &report.database;
    let po = &report.print_options;
    let si = &report.summary_info;

    let formulas: Vec<serde_json::Value> = dd
        .field_definitions
        .iter()
        .filter_map(|f| match &f.kind {
            FieldKindData::Formula(ff) => Some(json!({
                "name": f.name,
                "syntax": format!("{:?}", ff.syntax),
                "text": ff.text.0,
            })),
            _ => None,
        })
        .collect();
    let parameters: Vec<serde_json::Value> = dd
        .field_definitions
        .iter()
        .filter_map(|f| match &f.kind {
            FieldKindData::Parameter(p) => Some(json!({
                "name": f.name,
                "valueType": format!("{:?}", f.value_type),
                "prompt": p.prompt_text,
                "discreteOrRange": format!("{:?}", p.discrete_or_range_kind),
                "allowMultipleValues": p.allow_multiple_values,
            })),
            _ => None,
        })
        .collect();
    let tables: Vec<serde_json::Value> = db
        .tables
        .iter()
        .map(|t| {
            let is_cmd = t.command_text.as_deref().is_some_and(|s| !s.is_empty());
            json!({
                "name": t.name,
                "alias": t.alias,
                "isCommand": is_cmd,
                "commandText": t.command_text,
                "columnCount": t.data_fields.len(),
            })
        })
        .collect();
    let sql_exprs: Vec<(String, String)> = dd
        .field_definitions
        .iter()
        .filter_map(|f| match &f.kind {
            FieldKindData::SqlExpression(se) => Some((f.name.clone(), se.text.clone())),
            _ => None,
        })
        .collect();
    let sel = dd
        .record_selection
        .as_ref()
        .map(|f| f.0.as_str())
        .filter(|s| !s.trim().is_empty());
    let extracted_sql = build_query_for_report(report, &sql_exprs, sel, &[], Dialect::Postgres)
        .ok()
        .map(|q| {
            json!({
                "dialect": "postgres",
                "sql": q.sql,
                "columnCount": q.columns.len(),
                "notPushed": q.not_pushed,
            })
        });
    let alerts: Vec<serde_json::Value> = dd
        .alerts
        .iter()
        .map(|a| {
            json!({
                "name": a.name,
                "condition": a.condition.0,
                "message": a.message_formula.as_ref().map(|m| m.0.as_str()),
            })
        })
        .collect();
    let subreports: Vec<&str> = report.subreports.iter().map(|s| s.name.as_str()).collect();
    let section_count: usize = report
        .report_definition
        .areas
        .iter()
        .map(|a| a.sections.len())
        .sum();
    let object_count = report.objects().count();
    let command_count = db
        .tables
        .iter()
        .filter(|t| t.command_text.as_deref().is_some_and(|s| !s.is_empty()))
        .count();

    json!({
        "crystalVersion": report.version,
        "authoringVersion": report.authoring_version.to_string(),
        "summaryInfo": {
            "title": si.title,
            "subject": si.subject,
            "author": si.author,
            "keywords": si.keywords,
            "comments": si.comments,
            "revisionNumber": si.revision_number,
            "lastSavedBy": si.last_saved_by,
        },
        "hasSavedData": report.has_saved_data || report.saved_data.is_some(),
        "savedRowCount": report.saved_data.as_ref().map_or(0, |s| s.rows.len()),
        "page": {
            "contentWidthTwips": po.content_width.0,
            "contentHeightTwips": po.content_height.0,
            "landscape": po.paper_orientation == PaperOrientation::Landscape,
            "orientation": format!("{:?}", po.paper_orientation),
            "marginsTwips": {
                "left": po.margins.left.0,
                "right": po.margins.right.0,
                "top": po.margins.top.0,
                "bottom": po.margins.bottom.0,
            },
        },
        "counts": {
            "areas": report.report_definition.areas.len(),
            "sections": section_count,
            "objects": object_count,
            "tables": db.tables.len(),
            "commands": command_count,
            "parameters": parameters.len(),
            "formulas": formulas.len(),
            "customFunctions": dd.custom_functions.len(),
            "alerts": dd.alerts.len(),
            "groups": dd.groups.len(),
            "subreports": report.subreports.len(),
        },
        "tables": tables,
        "sql": extracted_sql,
        "parameters": parameters,
        "formulas": formulas,
        "alerts": alerts,
        "subreports": subreports,
        "coverage": coverage,
    })
}

fn render_report(report: &Report, opts: &WasmRenderOptions) -> Result<WasmRenderResult, String> {
    let format = opts
        .format
        .as_deref()
        .unwrap_or("pdf")
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        format.as_str(),
        "pdf" | "svg" | "html" | "csv" | "tsv" | "json-rows" | "xlsx"
    ) {
        return Err(format!(
            "unsupported format `{format}`; expected pdf, svg, html, csv, tsv, json-rows, or xlsx"
        ));
    }

    let ufl_registry = match opts.ufl_pack.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(pack) if pack.eq_ignore_ascii_case("common") => Some(UflRegistry::with_common_ufls()),
        Some(other) => {
            return Err(format!(
                "unknown uflPack `{other}` (supported packs: `common`)"
            ));
        }
    };

    let locale = match opts.locale.as_deref().map(str::trim) {
        None | Some("") => Locale::from_tag("en-US"),
        Some(tag) => Locale::from_tag(tag),
    };

    let mut effective_report: Option<Report> = None;
    if let Some(sel) = opts.selection.as_deref().filter(|s| !s.trim().is_empty()) {
        let mut cloned = report.clone();
        let existing = cloned
            .data_definition
            .record_selection
            .as_ref()
            .map(|f| f.0.trim())
            .unwrap_or("");
        cloned.data_definition.record_selection = Some(if existing.is_empty() {
            Formula(sel.to_string())
        } else {
            Formula(format!("({existing}) And ({sel})"))
        });
        effective_report = Some(cloned);
    }
    let report_ref = effective_report.as_ref().unwrap_or(report);

    let params = parse_params(&opts.params)?;
    let as_of = opts.as_of_unix.map(DateTimeSpecials::from_unix_seconds);
    let data_sink = CollectingSink::new();

    let default_table = report_ref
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

    // Load data source (inline JSON / CSV / XML, else embedded saved data, else empty).
    let json_ds: Option<JsonDataSet>;
    let xml_ds: Option<XmlDataSet>;
    let source: Box<dyn RowSource> = if let Some(val) = &opts.json_data {
        let raw = serde_json::to_string(val).map_err(|e| format!("encoding jsonData: {e}"))?;
        let ds = JsonDataSet::parse_any(default_table, &raw)
            .map_err(|e| format!("parsing jsonData: {e}"))?;
        let src = if let Some(tbl) = opts.json_table.as_deref() {
            ds.table(tbl).cloned().ok_or_else(|| {
                format!(
                    "JSON table `{tbl}` not found (available tables: {:?})",
                    ds.table_names()
                )
            })?
        } else if !report_ref.database.tables.is_empty() {
            ds.source_for_report(report_ref)
                .map_err(|e| format!("binding jsonData to report schema: {e}"))?
        } else {
            ds.table_names()
                .first()
                .and_then(|name| ds.table(name))
                .cloned()
                .ok_or_else(|| "JSON dataset contains no tables".to_string())?
        };
        json_ds = Some(ds);
        xml_ds = None;
        Box::new(src)
    } else if let Some(csv) = &opts.csv_data {
        let delimiter = match opts.csv_delimiter.as_deref() {
            Some(d) => parse_csv_delimiter(d)?,
            None => b',',
        };
        let csv_opts = CsvSourceOptions {
            delimiter,
            empty_as_null: true,
        };
        let src = if !report_ref.database.tables.is_empty() {
            CsvRowSource::from_csv_for_report(report_ref, csv, &csv_opts)
                .map_err(|e| format!("parsing csvData: {e}"))?
        } else {
            CsvRowSource::from_csv_str(default_table, csv, &csv_opts)
                .map_err(|e| format!("parsing csvData: {e}"))?
        };
        json_ds = None;
        xml_ds = None;
        Box::new(src)
    } else if let Some(xml) = &opts.xml_data {
        let ds = match opts.xsd_data.as_deref() {
            Some(xsd) => XmlDataSet::parse_with_xsd(xml, xsd)
                .map_err(|e| format!("parsing xmlData with XSD: {e}"))?,
            None => XmlDataSet::parse(xml).map_err(|e| format!("parsing xmlData: {e}"))?,
        };
        let src = if let Some(tbl) = opts.xml_table.as_deref() {
            ds.table(tbl).cloned().ok_or_else(|| {
                format!(
                    "XML table `{tbl}` not found (available tables: {:?})",
                    ds.table_names()
                )
            })?
        } else if !report_ref.database.tables.is_empty() {
            ds.source_for_report(report_ref)
                .map_err(|e| format!("binding xmlData to report schema: {e}"))?
        } else {
            ds.table_names()
                .first()
                .and_then(|name| ds.table(name))
                .cloned()
                .ok_or_else(|| "XML dataset contains no tables".to_string())?
        };
        json_ds = None;
        xml_ds = Some(ds);
        Box::new(src)
    } else if let Some(saved) = &report_ref.saved_data {
        json_ds = None;
        xml_ds = None;
        Box::new(SavedDataSource::new(saved))
    } else {
        json_ds = None;
        xml_ds = None;
        Box::new(EmptySource)
    };

    let mut dataset = build_dataset_opts(
        source.as_ref(),
        &report_ref.data_definition,
        DatasetOptions {
            params: Some(&params),
            sink: Some(&data_sink),
            datetime: as_of,
            ufls: ufl_registry.as_ref(),
            ..Default::default()
        },
    );
    dataset.params = params;
    let row_count = dataset.row_count;

    let scope: Option<&dyn ScopeData> = if let Some(ds) = &json_ds {
        Some(ds as &dyn ScopeData)
    } else if let Some(ds) = &xml_ds {
        Some(ds as &dyn ScopeData)
    } else {
        None
    };

    let font_map = opts.font_map.clone();

    let mut doc = render_with(
        report_ref,
        RenderOptions {
            datasource: RenderSource::Dataset(&dataset),
            locale,
            scope,
            as_of,
            fonts: FontSource::Bundled,
            font_map: font_map.clone(),
            ufls: ufl_registry.as_ref(),
            ..Default::default()
        },
    );

    if let Some(pages_spec) = opts.pages.as_deref().filter(|s| !s.trim().is_empty()) {
        let selected = resolve_page_range(pages_spec, doc.pages.len())?;
        doc = doc.slice_pages(&selected);
    }

    let mut diagnostics: Vec<WasmDiagnostic> =
        rpt_render::data_diagnostics::from_evals(&data_sink.into_diagnostics())
            .into_iter()
            .chain(doc.diagnostics.iter().cloned())
            .map(|d| WasmDiagnostic {
                severity: format!("{:?}", d.severity),
                kind: format!("{:?}", d.kind),
                message: d.message,
                source: d.source,
            })
            .collect();
    diagnostics.shrink_to_fit();

    let alerts: Vec<WasmAlert> = doc
        .alerts
        .iter()
        .map(|a| WasmAlert {
            name: a.name.clone(),
            message: a.message.clone(),
            record_numbers: a.record_numbers.clone(),
        })
        .collect();

    let page_count = doc.pages.len();
    let bytes = match format.as_str() {
        "pdf" => try_render_document(
            &doc,
            &PdfOptions {
                fonts: FontSource::Bundled,
                font_map,
                ..PdfOptions::default()
            },
        )
        .map_err(|e| format!("PDF render failed: {e}"))?,
        "svg" => {
            if let Some(p) = opts.page {
                if p == 0 || p > page_count {
                    return Err(format!(
                        "page {p} out of range (report rendered {page_count} page(s))"
                    ));
                }
                render_page_svg(&doc.pages[p - 1], &doc.assets, &SvgOptions::default()).into_bytes()
            } else {
                let svgs = render_document_svg(&doc, &SvgOptions::default());
                svgs.into_iter().next().unwrap_or_default().into_bytes()
            }
        }
        "html" => render_document_html(&doc, &HtmlOptions::default()).into_bytes(),
        "csv" => render_document_csv(&doc, &CsvOptions::default()).into_bytes(),
        "tsv" => render_document_csv(&doc, &CsvOptions::tsv()).into_bytes(),
        "json-rows" => render_document_json(&doc, &JsonOptions::default()).into_bytes(),
        "xlsx" => render_document_xlsx(
            &doc,
            &XlsxOptions {
                mode: if opts.data_only {
                    XlsxMode::DataOnly
                } else {
                    XlsxMode::Formatted
                },
                ..XlsxOptions::default()
            },
        ),
        _ => unreachable!(),
    };

    Ok(WasmRenderResult {
        bytes,
        format,
        page_count,
        row_count,
        diagnostics,
        alerts,
    })
}

fn parse_params(map: &BTreeMap<String, serde_json::Value>) -> Result<Parameters, String> {
    let mut out = Parameters::new();
    for (k, v) in map {
        out.insert(normalize_param_name(k), json_to_formula_value(v)?);
    }
    Ok(out)
}

fn json_to_formula_value(v: &serde_json::Value) -> Result<FormulaValue, String> {
    match v {
        serde_json::Value::Null => Ok(FormulaValue::Null),
        serde_json::Value::Bool(b) => Ok(FormulaValue::Bool(*b)),
        serde_json::Value::Number(n) => n
            .as_f64()
            .map(FormulaValue::Number)
            .ok_or_else(|| format!("numeric parameter `{n}` out of f64 range")),
        serde_json::Value::String(s) => Ok(parse_string_param(s)),
        serde_json::Value::Array(items) => {
            let mut vals = Vec::with_capacity(items.len());
            for item in items {
                vals.push(json_to_formula_value(item)?);
            }
            Ok(FormulaValue::Array(vals))
        }
        serde_json::Value::Object(_) => Err("object values are not valid report parameters".into()),
    }
}

fn parse_string_param(s: &str) -> FormulaValue {
    let trimmed = s.trim();
    if trimmed.len() == 10 {
        let bytes = trimmed.as_bytes();
        if bytes[4] == b'-' && bytes[7] == b'-' {
            if let (Ok(y), Ok(m), Ok(d)) = (
                trimmed[0..4].parse::<i32>(),
                trimmed[5..7].parse::<u8>(),
                trimmed[8..10].parse::<u8>(),
            ) {
                if (1..=12).contains(&m) && (1..=31).contains(&d) {
                    return FormulaValue::Date(Date::new(y, m, d));
                }
            }
        }
    }
    if trimmed.len() == 19 {
        let bytes = trimmed.as_bytes();
        if bytes[4] == b'-'
            && bytes[7] == b'-'
            && (bytes[10] == b'T' || bytes[10] == b' ')
            && bytes[13] == b':'
            && bytes[16] == b':'
        {
            if let (Ok(y), Ok(mo), Ok(d), Ok(h), Ok(mi), Ok(se)) = (
                trimmed[0..4].parse::<i32>(),
                trimmed[5..7].parse::<u8>(),
                trimmed[8..10].parse::<u8>(),
                trimmed[11..13].parse::<u8>(),
                trimmed[14..16].parse::<u8>(),
                trimmed[17..19].parse::<u8>(),
            ) {
                if (1..=12).contains(&mo) && (1..=31).contains(&d) && h < 24 && mi < 60 && se < 60 {
                    return FormulaValue::DateTime(Date::new(y, mo, d), Time::new(h, mi, se));
                }
            }
        }
    }
    FormulaValue::Str(s.to_string())
}

fn parse_csv_delimiter(spec: &str) -> Result<u8, String> {
    match spec.trim().to_ascii_lowercase().as_str() {
        "," | "comma" => Ok(b','),
        "\t" | "\\t" | "tab" => Ok(b'\t'),
        ";" | "semicolon" => Ok(b';'),
        "|" | "pipe" => Ok(b'|'),
        other if other.len() == 1 && other.is_ascii() => Ok(other.as_bytes()[0]),
        _ => Err(format!(
            "invalid csvDelimiter `{spec}` (expected comma, tab, semicolon, pipe, or single ASCII char)"
        )),
    }
}

fn resolve_page_range(spec: &str, total: usize) -> Result<Vec<usize>, String> {
    if total == 0 {
        return Ok(Vec::new());
    }
    let mut keep = vec![false; total];
    for raw in spec.split(',') {
        let part = raw.trim();
        if part.is_empty() {
            return Err(format!("empty segment in page range `{spec}`"));
        }
        if let Some((start_s, end_s)) = part.split_once('-') {
            let start: usize = if start_s.trim().is_empty() {
                1
            } else {
                start_s
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid page number `{start_s}` in `{spec}`"))?
            };
            let end: usize = if end_s.trim().is_empty() {
                total
            } else {
                end_s
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid page number `{end_s}` in `{spec}`"))?
            };
            if start == 0 || end == 0 || start > end {
                return Err(format!("invalid page range `{part}` in `{spec}`"));
            }
            for p in start..=end.min(total) {
                keep[p - 1] = true;
            }
        } else {
            let p: usize = part
                .parse()
                .map_err(|_| format!("invalid page number `{part}` in `{spec}`"))?;
            if p == 0 {
                return Err(format!("page numbers are 1-based (`{spec}`)"));
            }
            if p <= total {
                keep[p - 1] = true;
            }
        }
    }
    let indices: Vec<usize> = keep
        .into_iter()
        .enumerate()
        .filter_map(|(i, on)| on.then_some(i + 1))
        .collect();
    if indices.is_empty() {
        return Err(format!(
            "page range `{spec}` matched none of the {total} rendered page(s)"
        ));
    }
    Ok(indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_KDL: &str = r#"
report version=1 {
    page orientation=portrait paper=letter content-width=10800 content-height=14400 margin-left=720 margin-right=720 margin-top=720 margin-bottom=720
    database {
        table t {
            column item value-type=string short-name=item long-name=t.item
            column amount value-type=number short-name=amount long-name=t.amount
        }
    }
    fields {
        formula AmtWords value-type=string "SpellNumber({t.amount})"
    }
    alert HighAmount condition="{t.amount} >= 100" message="\"High: \" + ToText({t.amount}, 0)"
    layout {
        area DetailArea1 kind=detail {
            section DetailSection1 height=360 {
                field Item x=0 y=0 w=3000 h=240 src="{t.item}" kind=database
                field Words x=3200 y=0 w=5000 h=240 src="{@AmtWords}" kind=formula
            }
        }
    }
}
"#;

    #[test]
    fn kdl_inspect_json_and_multi_format_render_with_ufl_and_alerts() {
        let info_str = inspect_kdl(SAMPLE_KDL).expect("inspect_kdl");
        let info: serde_json::Value = serde_json::from_str(&info_str).unwrap();
        assert_eq!(info["counts"]["formulas"], 1);
        assert_eq!(info["counts"]["alerts"], 1);

        let full_json = kdl_to_json(SAMPLE_KDL).expect("kdl_to_json");
        assert!(full_json.contains("AmtWords"));

        let opts = json!({
            "format": "csv",
            "uflPack": "common",
            "jsonData": [
                {"item": "Widget", "amount": 42},
                {"item": "Turbine", "amount": 125}
            ]
        })
        .to_string();
        let res = render_kdl(SAMPLE_KDL, Some(&opts)).expect("render_kdl csv");
        assert_eq!(res.format, "csv");
        assert_eq!(res.page_count, 1);
        assert_eq!(res.row_count, 2);
        let csv = String::from_utf8(res.bytes.clone()).unwrap();
        assert!(csv.contains("Widget") && csv.contains("Forty-Two"), "{csv}");
        assert!(
            csv.contains("Turbine") && csv.contains("One Hundred Twenty-Five"),
            "{csv}"
        );
        assert_eq!(res.alerts.len(), 1);
        assert_eq!(res.alerts[0].name, "HighAmount");
        assert_eq!(res.alerts[0].message, "High: 125");
        assert_eq!(res.alerts[0].record_numbers, vec![2]);

        let pdf_opts = json!({
            "format": "pdf",
            "uflPack": "common",
            "fontMap": { "Calibri": "Liberation Sans" },
            "jsonData": [{"item": "Widget", "amount": 42}]
        })
        .to_string();
        let pdf = render_kdl(SAMPLE_KDL, Some(&pdf_opts)).expect("render_kdl pdf");
        assert!(pdf.bytes.starts_with(b"%PDF-"));

        let xlsx_opts = json!({
            "format": "xlsx",
            "uflPack": "common",
            "jsonData": [{"item": "Widget", "amount": 42}]
        })
        .to_string();
        let xlsx = render_kdl(SAMPLE_KDL, Some(&xlsx_opts)).expect("render_kdl xlsx");
        assert!(xlsx.bytes.starts_with(b"PK\x03\x04"));
    }

    #[test]
    fn binary_rpt_inspect_convert_and_render_saved_data() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/reports/worrall/SportsTeams.rpt");
        let bytes = std::fs::read(&path).expect("read fixture");
        let overview = inspect_rpt(&bytes).expect("inspect_rpt");
        let parsed: serde_json::Value = serde_json::from_str(&overview).unwrap();
        assert_eq!(parsed["hasSavedData"], true);
        assert!(parsed["counts"]["objects"].as_u64().unwrap_or(0) > 0);

        let kdl = rpt_to_kdl(&bytes).expect("rpt_to_kdl");
        assert!(kdl.contains("report"));

        let json_dump = rpt_to_json(&bytes).expect("rpt_to_json");
        assert!(json_dump.contains("report_definition"));

        let pdf = render_rpt(&bytes, Some(r#"{"format":"pdf"}"#)).expect("render_rpt pdf");
        assert!(pdf.bytes.starts_with(b"%PDF-"));
        assert!(pdf.page_count >= 1);

        let svg = render_rpt(&bytes, Some(r#"{"format":"svg","page":1}"#)).expect("render_rpt svg");
        let svg_text = String::from_utf8(svg.bytes).unwrap();
        assert!(svg_text.contains("<svg"));

        let html = render_rpt(&bytes, Some(r#"{"format":"html"}"#)).expect("render_rpt html");
        let html_text = String::from_utf8(html.bytes).unwrap();
        assert!(html_text.contains("<!DOCTYPE html>"));
    }
}

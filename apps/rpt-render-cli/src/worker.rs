//! Persistent JSON-lines batch worker mode (`rpt-render --worker`).
//!
//! Loads the font library (`CosmicLayout`) once at startup and caches decoded `.rpt`/`.rpt.kdl`
//! templates by `(path, mtime, size)`, then reads one JSON render request per stdin line and
//! writes one JSON response line per job to stdout (with human diagnostics routed strictly to
//! stderr). Designed so .NET, Java, Node.js, and Python hosts can render high-volume batches
//! without paying per-report process startup, font scanning, or OLE2 decode overhead.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime};

use rpt_data::{EmptySource, RowSource, SavedDataSource};
use rpt_pages::{FontSpec, TextLayout};
use serde::{Deserialize, Serialize};

use crate::applog::{Comp, Level, Log};
use crate::error::RenderError;
use crate::output::{self, OutputFormat, OutputOptions, PageRangeSpec};
use crate::{
    check_selection, parse_csv_delimiter, parse_paper, report_diagnostics, resolve_format,
    resolve_locale, with_paper, with_selection, Cli, DataMode, Dest, DirImageResolver,
};

/// Maximum number of decoded report templates held in the worker's in-memory cache.
const MAX_CACHED_REPORTS: usize = 64;

/// A shared handle to one pre-loaded [`rpt_render::CosmicLayout`], allowing the worker to reuse
/// its scanned `FontSystem` and memoized font-metrics cache across every job.
#[derive(Debug)]
struct SharedCosmicLayout(Rc<rpt_render::CosmicLayout>);

impl TextLayout for SharedCosmicLayout {
    fn width_twips(&self, text: &str, font: &FontSpec) -> f64 {
        self.0.width_twips(text, font)
    }

    fn line_height_twips(&self, font: &FontSpec) -> f64 {
        self.0.line_height_twips(font)
    }

    fn ascent_twips(&self, font: &FontSpec) -> f64 {
        self.0.ascent_twips(font)
    }

    fn substituted_chars(&self, text: &str, font: &FontSpec) -> String {
        self.0.substituted_chars(text, font)
    }

    fn wrap(&self, text: &str, max_width_twips: f64, font: &FontSpec) -> Vec<String> {
        self.0.wrap(text, max_width_twips, font)
    }
}

/// Cache key for a decoded report template: path + file size + modification time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    path: PathBuf,
    len: u64,
    mtime: Option<SystemTime>,
}

/// One JSON-lines render request read from stdin.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkerRequest {
    /// Optional caller-supplied correlation identifier echoed back in the response.
    #[serde(default)]
    id: Option<serde_json::Value>,
    /// Path to `.rpt` or `.rpt.kdl` report file.
    input: String,
    /// Output file path (or directory for multi-page SVG / `--burst-group1`).
    output: String,
    /// Output format (`pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, `xlsx`); inferred from
    /// `output` extension when omitted.
    #[serde(default)]
    format: Option<String>,
    /// Optional datasource mode (`auto`, `saved`, `db`, `json`, `csv`, `xml`).
    #[serde(default)]
    mode: Option<String>,
    /// Path to a JSON dataset file.
    #[serde(default)]
    json: Option<String>,
    /// Inline JSON rows/tables (`[{...}]` or `{"Table": [{...}]}`), avoiding temp files.
    #[serde(default)]
    json_data: Option<serde_json::Value>,
    /// Optional table name inside a multi-table JSON dataset.
    #[serde(default)]
    json_table: Option<String>,
    /// Path to a CSV/TSV file.
    #[serde(default)]
    csv: Option<String>,
    /// Optional CSV delimiter (`comma`, `tab`, `semicolon`, `pipe`, or single ASCII char).
    #[serde(default)]
    csv_delimiter: Option<String>,
    /// Path to an XML/ADO.NET DataSet file.
    #[serde(default)]
    xml: Option<String>,
    /// Optional table name inside an XML dataset.
    #[serde(default)]
    xml_table: Option<String>,
    /// Optional standalone XSD schema file for XML datasets.
    #[serde(default)]
    xsd: Option<String>,
    /// Report parameter values (`{"Name": "Val"}` or `{"Name": ["A", "B"]}`).
    #[serde(default)]
    params: BTreeMap<String, serde_json::Value>,
    /// Optional Crystal-syntax record-selection formula ANDed onto the report's own.
    #[serde(default)]
    selection: Option<String>,
    /// Optional locale override (falls back to worker process `--locale` / host / `en-US`).
    #[serde(default)]
    locale: Option<String>,
    /// Optional paper size override (`letter`, `a4`, …).
    #[serde(default)]
    paper: Option<String>,
    /// Optional 1-based page slice (`1-5`, `1,3,7-`).
    #[serde(default)]
    pages: Option<String>,
    /// Optional single 1-based page number for SVG output.
    #[serde(default)]
    page: Option<usize>,
    /// For XLSX output, emit raw unstyled data cells.
    #[serde(default)]
    data_only: bool,
}

/// One triggered report alert reported in a worker JSON response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerAlert {
    name: String,
    message: String,
    record_numbers: Vec<i64>,
}

/// One JSON-lines response written to stdout after each job.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<serde_json::Value>,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warnings: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    alerts: Vec<WorkerAlert>,
    elapsed_ms: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

struct JobStats {
    output: String,
    format: &'static str,
    rows: usize,
    pages: usize,
    bytes: u64,
    warnings: usize,
    alerts: Vec<WorkerAlert>,
}

/// Run the persistent JSON-lines worker loop until stdin reaches EOF.
pub(crate) fn run_worker(base: &Cli, log: &Log) -> Result<(), RenderError> {
    if let Some(dir) = &base.font_dir {
        if !dir.is_dir() {
            return Err(RenderError::Io(
                format!("--font-dir `{}` is not a readable directory", dir.display()),
                io::Error::new(io::ErrorKind::NotFound, "directory not found"),
            ));
        }
    }

    let fonts = base.fonts();
    let mut provider = rpt_render::FontProvider::from_source(fonts.clone());
    if !base.font_map.is_empty() {
        provider = provider.with_aliases(base.font_map.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    let shared_layout = Rc::new(rpt_render::CosmicLayout::new(provider));
    let image_resolver = base.image_dir.as_deref().map(DirImageResolver::new);
    let ufl_registry = base.ufl_registry();
    let mut cache: HashMap<CacheKey, Rc<rpt_render::ReportDocument>> = HashMap::new();

    log.info(
        Comp::Render,
        "worker ready — reading JSON-lines requests from stdin (one job per line)",
    );

    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| RenderError::Io("reading stdin".into(), e))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let started = Instant::now();
        let response = match serde_json::from_str::<WorkerRequest>(trimmed) {
            Err(err) => WorkerResponse {
                id: None,
                ok: false,
                output: None,
                format: None,
                rows: None,
                pages: None,
                bytes: None,
                warnings: None,
                alerts: Vec::new(),
                elapsed_ms: started.elapsed().as_millis(),
                error: Some(format!("invalid JSON request: {err}")),
            },
            Ok(req) => {
                let id = req.id.clone();
                match execute_job(
                    base,
                    &req,
                    &shared_layout,
                    image_resolver.as_ref(),
                    ufl_registry.as_ref(),
                    &mut cache,
                ) {
                    Ok(stats) => WorkerResponse {
                        id,
                        ok: true,
                        output: Some(stats.output),
                        format: Some(stats.format),
                        rows: Some(stats.rows),
                        pages: Some(stats.pages),
                        bytes: Some(stats.bytes),
                        warnings: Some(stats.warnings),
                        alerts: stats.alerts,
                        elapsed_ms: started.elapsed().as_millis(),
                        error: None,
                    },
                    Err(err) => WorkerResponse {
                        id,
                        ok: false,
                        output: None,
                        format: None,
                        rows: None,
                        pages: None,
                        bytes: None,
                        warnings: None,
                        alerts: Vec::new(),
                        elapsed_ms: started.elapsed().as_millis(),
                        error: Some(err.to_string()),
                    },
                }
            }
        };
        let encoded = serde_json::to_string(&response)
            .map_err(|e| RenderError::Output(format!("JSON encode failed: {e}")))?;
        writeln!(stdout, "{encoded}")
            .and_then(|()| stdout.flush())
            .map_err(|e| RenderError::Io("writing stdout".into(), e))?;
    }
    Ok(())
}

fn load_cached(
    path: &str,
    cache: &mut HashMap<CacheKey, Rc<rpt_render::ReportDocument>>,
) -> Result<Rc<rpt_render::ReportDocument>, RenderError> {
    let p = PathBuf::from(path);
    let meta =
        std::fs::metadata(&p).map_err(|e| RenderError::Io(format!("cannot read `{path}`"), e))?;
    let key = CacheKey {
        path: p,
        len: meta.len(),
        mtime: meta.modified().ok(),
    };
    if let Some(doc) = cache.get(&key) {
        return Ok(Rc::clone(doc));
    }
    let loaded = Rc::new(rpt_render::ReportDocument::load(path)?);
    if cache.len() >= MAX_CACHED_REPORTS {
        cache.clear();
    }
    cache.insert(key, Rc::clone(&loaded));
    Ok(loaded)
}

fn flatten_params(map: &BTreeMap<String, serde_json::Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (k, v) in map {
        match v {
            serde_json::Value::Array(items) => {
                for item in items {
                    out.push((k.clone(), json_scalar_to_string(item)));
                }
            }
            other => out.push((k.clone(), json_scalar_to_string(other))),
        }
    }
    out
}

fn json_scalar_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn execute_job(
    base: &Cli,
    req: &WorkerRequest,
    shared_layout: &Rc<rpt_render::CosmicLayout>,
    image_resolver: Option<&DirImageResolver>,
    ufls: Option<&rpt_render::UflRegistry>,
    cache: &mut HashMap<CacheKey, Rc<rpt_render::ReportDocument>>,
) -> Result<JobStats, RenderError> {
    if req.output.trim().is_empty() || req.output.trim() == "-" {
        return Err(RenderError::Output(
            "worker request `output` must be a file or directory path (stdout is reserved for \
             JSON-lines responses)"
                .into(),
        ));
    }
    let explicit_fmt = match &req.format {
        Some(f) => Some(OutputFormat::parse(f).map_err(RenderError::Output)?),
        None => None,
    };
    let effective_format =
        resolve_format(explicit_fmt, Some(&req.output)).map_err(RenderError::Output)?;
    if req.page.is_some() && req.pages.is_some() {
        return Err(RenderError::Output(
            "`page` and `pages` are mutually exclusive".into(),
        ));
    }
    if req.page.is_some() && effective_format != OutputFormat::Svg {
        return Err(RenderError::Output(
            "`page` only applies to SVG output".into(),
        ));
    }
    if req.data_only && effective_format != OutputFormat::Xlsx {
        return Err(RenderError::Output(
            "`dataOnly` only applies to XLSX output".into(),
        ));
    }
    let page_range = match &req.pages {
        Some(spec) => Some(PageRangeSpec::parse(spec).map_err(RenderError::Output)?),
        None => None,
    };

    let loaded = load_cached(&req.input, cache)?;
    let paper_report;
    let selected_report;
    let mut report = loaded.report();
    if let Some(p) = &req.paper {
        let size = parse_paper(p).map_err(RenderError::Output)?;
        paper_report = with_paper(report, size);
        report = &paper_report;
    } else if let Some(size) = base.paper {
        paper_report = with_paper(report, size);
        report = &paper_report;
    }
    let eff_selection = match &req.selection {
        Some(s) => Some(check_selection(s).map_err(RenderError::Output)?),
        None => base.selection.clone(),
    };
    if let Some(sel) = &eff_selection {
        selected_report = with_selection(report, sel);
        report = &selected_report;
    }

    let job_log = Log::new(Level::Quiet);
    let mut job_cli = base.clone();
    job_cli.input = req.input.clone();
    job_cli.output = Some(req.output.clone());
    job_cli.locale = req.locale.clone().or_else(|| base.locale.clone());
    job_cli.params = flatten_params(&req.params);
    job_cli.mode = resolve_worker_mode(req)?;

    let render_locale = resolve_locale(&job_cli, &job_log);
    let parameters = crate::report_parameters(report, &job_cli, &job_log)?;
    let as_of = rpt_render::default_as_of();
    let data_sink = rpt_data::CollectingSink::new();

    // Support inline `jsonData` directly without touching the filesystem; otherwise reuse the
    // standard CLI datasource resolver.
    let (mut dataset, json_scope_inline, resolved_rows) = if let Some(inline) = &req.json_data {
        let json_str = serde_json::to_string(inline)
            .map_err(|e| RenderError::Output(format!("invalid jsonData: {e}")))?;
        let default_table = req
            .json_table
            .as_deref()
            .or_else(|| {
                report.database.tables.first().map(|t| {
                    if t.alias.is_empty() {
                        t.name.as_str()
                    } else {
                        t.alias.as_str()
                    }
                })
            })
            .unwrap_or("data");
        let ds = rpt_db_json::JsonDataSet::parse_any(default_table, &json_str)
            .map_err(|e| RenderError::Output(format!("cannot parse jsonData: {e}")))?;
        let src = if let Some(name) = req.json_table.as_deref() {
            ds.table(name).cloned().ok_or_else(|| {
                RenderError::Output(format!(
                    "JSON table {name:?} not found (available: {:?})",
                    ds.table_names()
                ))
            })?
        } else if !report.database.tables.is_empty() {
            ds.source_for_report(report)
                .map_err(|e| RenderError::Output(format!("cannot resolve jsonData table: {e}")))?
        } else {
            ds.table_names()
                .first()
                .and_then(|name| ds.table(name))
                .cloned()
                .ok_or_else(|| RenderError::Output("jsonData contains no tables".into()))?
        };
        let dataset = rpt_data::build_dataset_opts(
            &src,
            &report.data_definition,
            rpt_data::DatasetOptions {
                params: Some(&parameters),
                sink: Some(&data_sink),
                datetime: Some(as_of),
                ufls,
                ..Default::default()
            },
        );
        (dataset, Some(ds), None)
    } else if matches!(job_cli.mode, DataMode::Saved | DataMode::Auto) {
        let saved_holder;
        let source: &dyn RowSource = match &report.saved_data {
            Some(sd) => {
                saved_holder = SavedDataSource::from_report(sd, report);
                &saved_holder
            }
            None => &EmptySource,
        };
        let dataset = rpt_data::build_dataset_opts(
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
        (dataset, None, None)
    } else {
        let rows = crate::resolve_rows(&job_cli, report, &parameters, &job_log)?;
        let dataset = rpt_data::build_dataset_opts(
            rows.source.as_ref(),
            &report.data_definition,
            rpt_data::DatasetOptions {
                params: Some(&parameters),
                sink: Some(&data_sink),
                datetime: Some(as_of),
                ufls,
                ..Default::default()
            },
        );
        (dataset, None, Some(rows))
    };
    dataset.params = parameters;
    let selected_rows = dataset.iter_detail_rows().len();
    let data_diagnostics = rpt_render::data_diagnostics::from_evals(&data_sink.into_diagnostics());

    #[cfg(feature = "db")]
    let live_scope;
    let scope_data: Option<&dyn rpt_render::ScopeData> = if let Some(ds) = &json_scope_inline {
        Some(ds as &dyn rpt_render::ScopeData)
    } else if let Some(rows) = &resolved_rows {
        if let Some(ds) = &rows.xml_dataset {
            Some(ds as &dyn rpt_render::ScopeData)
        } else if let Some(ds) = &rows.json_dataset {
            Some(ds as &dyn rpt_render::ScopeData)
        } else {
            #[cfg(feature = "db")]
            match &rows.resolver {
                Some(r) => {
                    live_scope = crate::datasource::LiveScopeData {
                        resolver: r,
                        log: &job_log,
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
        }
    } else {
        None
    };

    let mut doc = rpt_render::render_with(
        report,
        rpt_render::RenderOptions {
            datasource: rpt_render::RenderSource::Dataset(&dataset),
            locale: render_locale,
            scope: scope_data,
            as_of: Some(as_of),
            fonts: base.fonts(),
            font_map: base.font_map.clone(),
            image_resolver: image_resolver.map(|r| r as &dyn rpt_render::ImageResolver),
            ufls,
            text_layout: Some(Box::new(SharedCosmicLayout(Rc::clone(shared_layout)))),
            ..Default::default()
        },
    );

    report_diagnostics(data_diagnostics.iter().chain(&doc.diagnostics), &job_log);
    if let Some(spec) = &page_range {
        let selected = spec.resolve(doc.pages.len()).map_err(RenderError::Output)?;
        doc = doc.slice_pages(&selected);
    }

    let semantics = base.semantics(report);
    let pdf_opts = base.pdf_options(semantics);
    let out_opts = OutputOptions {
        format: effective_format,
        page: req.page,
        data_only: req.data_only,
    };
    let dest = Dest::File(req.output.clone());
    output::write_output(&dest, &doc, &pdf_opts, &out_opts, &job_log)?;

    let bytes = output_bytes(Path::new(&req.output));
    let alerts = doc
        .alerts
        .iter()
        .map(|a| WorkerAlert {
            name: a.name.clone(),
            message: a.message.clone(),
            record_numbers: a.record_numbers.clone(),
        })
        .collect();
    Ok(JobStats {
        output: req.output.clone(),
        format: effective_format.label(),
        rows: selected_rows,
        pages: doc.pages.len(),
        bytes,
        warnings: job_log.warning_count(),
        alerts,
    })
}

fn resolve_worker_mode(req: &WorkerRequest) -> Result<DataMode, RenderError> {
    if req.json_data.is_some() {
        return Ok(DataMode::Auto);
    }
    if let Some(path) = &req.json {
        return Ok(DataMode::Json {
            path: path.clone(),
            table: req.json_table.clone(),
        });
    }
    if let Some(path) = &req.csv {
        let delimiter = match &req.csv_delimiter {
            Some(d) => parse_csv_delimiter(d).map_err(RenderError::Output)?,
            None => b',',
        };
        return Ok(DataMode::Csv {
            path: path.clone(),
            delimiter,
        });
    }
    if let Some(path) = &req.xml {
        return Ok(DataMode::Xml {
            path: path.clone(),
            xsd: req.xsd.clone(),
            table: req.xml_table.clone(),
        });
    }
    match req.mode.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("auto") => Ok(DataMode::Auto),
        Some("saved") => Ok(DataMode::Saved),
        Some("db") => Ok(DataMode::Db),
        Some(other) => Err(RenderError::Output(format!(
            "unknown worker mode {other:?} (expected auto, saved, db, json, csv, or xml)"
        ))),
    }
}

fn output_bytes(path: &Path) -> u64 {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.is_file() {
            return meta.len();
        }
        if meta.is_dir() {
            if let Ok(rd) = std::fs::read_dir(path) {
                return rd
                    .filter_map(Result::ok)
                    .filter_map(|e| e.metadata().ok())
                    .filter(|m| m.is_file())
                    .map(|m| m.len())
                    .sum();
            }
        }
    }
    0
}

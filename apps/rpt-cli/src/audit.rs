//! `audit` — scan a directory (or single file) of `.rpt` / `.rpt.kdl` reports and emit an
//! estate-scale migration-readiness matrix (`table`, `--json`, or `--csv`).
//!
//! Designed for triaging estates of dozens or hundreds of Crystal Reports without SAP or database
//! access: reports tables, servers, subreport depth, formula errors, likely UFL calls, charts /
//! cross-tabs / maps / alerts / OLAP / Flash objects, dynamic image formulas, pass-timing
//! dependencies, non-pushed selection clauses, saved-data status, and decode coverage.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use rpt_formula::{
    is_builtin, parse, validate, Node, NodeKind, Severity, Syntax, ValidationContext, VarScope,
};
use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::model::{FormulaSyntax, FormulaVariableScope, Report, ReportObjectKind};
use rpt_reader::{error_chain, Rpt};
use serde::Serialize;

use crate::util::{print_json, CliError};

pub(crate) const HELP: &str = "\
rpt audit — scan a directory of .rpt / .rpt.kdl files for migration readiness

Recursively walks <dir> (or inspects a single report file) without contacting any database and
produces a migration-readiness matrix across the estate: tables, servers, subreport depth,
parameters, formula errors, likely UFL calls, charts/cross-tabs/maps/alerts/OLAP/Flash, dynamic
image location formulas, pass-timing dependencies (WhilePrinting/Shared), non-pushed record
selection clauses, saved-data status, and decode coverage.

USAGE:
    rpt audit <dir | file.rpt | file.rpt.kdl> [OPTIONS]

OPTIONS:
    --json         emit structured JSON summary + per-report records to stdout
    --csv          emit RFC 4180 CSV (one row per report) to stdout for Excel / BI / DuckDB
    -h, --help     show this help

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
";

/// Output format for `rpt audit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuditFormat {
    Table,
    Json,
    Csv,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditRow {
    path: String,
    source_format: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    tables: usize,
    servers: Vec<String>,
    subreports: usize,
    subreport_depth: usize,
    parameters: usize,
    formulas: usize,
    formula_errors: usize,
    likely_ufls: Vec<String>,
    charts: usize,
    crosstabs: usize,
    maps: usize,
    alerts: usize,
    olap_or_flash: usize,
    dynamic_images: usize,
    pass_timing: Vec<String>,
    non_pushed_selection: usize,
    has_saved_data: bool,
    saved_data_rows: Option<usize>,
    unknown_records: usize,
    coverage_complete: bool,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditTotals {
    tables: usize,
    subreports: usize,
    parameters: usize,
    formulas: usize,
    formula_errors: usize,
    reports_with_ufls: usize,
    charts: usize,
    crosstabs: usize,
    maps: usize,
    alerts: usize,
    olap_or_flash: usize,
    dynamic_images: usize,
    reports_with_pass_timing: usize,
    reports_with_non_pushed_selection: usize,
    reports_with_saved_data: usize,
    incomplete_decodes: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditOutput {
    root: String,
    scanned: usize,
    ok: usize,
    failed: usize,
    totals: AuditTotals,
    reports: Vec<AuditRow>,
}

/// Recursively collect `.rpt` and `.rpt.kdl`/`.kdl` files under `root`, sorted deterministically.
pub(crate) fn collect_report_files(root: &Path, rpt_only: bool) -> Result<Vec<PathBuf>, CliError> {
    if !root.exists() {
        return Err(CliError::usage(format!(
            "path not found: `{}`",
            root.display()
        )));
    }
    if root.is_file() {
        return Ok(vec![root.to_path_buf()]);
    }
    let mut out = Vec::new();
    walk_dir(root, rpt_only, &mut out);
    out.sort();
    Ok(out)
}

fn walk_dir(dir: &Path, rpt_only: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_dir(&path, rpt_only, out);
        } else if ft.is_file() {
            let is_match = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("rpt") || (!rpt_only && e.eq_ignore_ascii_case("kdl"))
            });
            if is_match {
                out.push(path);
            }
        }
    }
}

/// Run `rpt audit` over `target` (directory or single file).
pub(crate) fn run(target: &str, format: AuditFormat) -> Result<(), CliError> {
    let root = Path::new(target);
    let files = collect_report_files(root, false)?;
    if files.is_empty() {
        return Err(CliError::usage(format!(
            "no .rpt or .rpt.kdl files found under `{target}`"
        )));
    }

    let mut rows = Vec::with_capacity(files.len());
    let mut totals = AuditTotals::default();
    let mut ok_count = 0usize;
    let mut failed_count = 0usize;

    for file in &files {
        let display_path = if root.is_dir() {
            file.strip_prefix(root)
                .unwrap_or(file)
                .to_string_lossy()
                .replace('\\', "/")
        } else {
            file.to_string_lossy().into_owned()
        };
        let row = audit_one(file, display_path);
        if row.status == "ok" {
            ok_count += 1;
            totals.tables += row.tables;
            totals.subreports += row.subreports;
            totals.parameters += row.parameters;
            totals.formulas += row.formulas;
            totals.formula_errors += row.formula_errors;
            if !row.likely_ufls.is_empty() {
                totals.reports_with_ufls += 1;
            }
            totals.charts += row.charts;
            totals.crosstabs += row.crosstabs;
            totals.maps += row.maps;
            totals.alerts += row.alerts;
            totals.olap_or_flash += row.olap_or_flash;
            totals.dynamic_images += row.dynamic_images;
            if !row.pass_timing.is_empty() {
                totals.reports_with_pass_timing += 1;
            }
            if row.non_pushed_selection > 0 {
                totals.reports_with_non_pushed_selection += 1;
            }
            if row.has_saved_data {
                totals.reports_with_saved_data += 1;
            }
            if !row.coverage_complete {
                totals.incomplete_decodes += 1;
            }
        } else {
            failed_count += 1;
        }
        rows.push(row);
    }

    let output = AuditOutput {
        root: target.to_string(),
        scanned: rows.len(),
        ok: ok_count,
        failed: failed_count,
        totals,
        reports: rows,
    };

    match format {
        AuditFormat::Json => print_json(&output),
        AuditFormat::Csv => print_csv(&output.reports),
        AuditFormat::Table => print_table(&output),
    }

    Ok(())
}

fn audit_one(file: &Path, display_path: String) -> AuditRow {
    let is_kdl = file
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("kdl"));
    let source_format = if is_kdl { "kdl" } else { "rpt" };

    let loaded: Result<(Report, usize, bool), String> = if is_kdl {
        std::fs::read_to_string(file)
            .map_err(|e| format!("cannot read `{}`: {e}", file.display()))
            .and_then(|text| {
                rpt_kdl::from_kdl_str(&text)
                    .map(|r| (r, 0usize, true))
                    .map_err(|e| e.to_string())
            })
    } else {
        Rpt::open(file)
            .map(|rpt| {
                let cov = rpt.decode_coverage();
                let unknown: usize = cov.streams.iter().map(|s| s.unknown_records).sum();
                let complete = cov.warning().is_none();
                (rpt.report().clone(), unknown, complete)
            })
            .map_err(|e| error_chain(&e))
    };

    let (report, unknown_records, coverage_complete) = match loaded {
        Ok(v) => v,
        Err(msg) => {
            return AuditRow {
                path: display_path,
                source_format,
                status: "error",
                error: Some(msg),
                tables: 0,
                servers: Vec::new(),
                subreports: 0,
                subreport_depth: 0,
                parameters: 0,
                formulas: 0,
                formula_errors: 0,
                likely_ufls: Vec::new(),
                charts: 0,
                crosstabs: 0,
                maps: 0,
                alerts: 0,
                olap_or_flash: 0,
                dynamic_images: 0,
                pass_timing: Vec::new(),
                non_pushed_selection: 0,
                has_saved_data: false,
                saved_data_rows: None,
                unknown_records: 0,
                coverage_complete: false,
            };
        }
    };

    let mut acc = Metrics::default();
    collect_metrics(&report, 0, &mut acc);

    AuditRow {
        path: display_path,
        source_format,
        status: "ok",
        error: None,
        tables: acc.tables,
        servers: acc.servers.into_iter().collect(),
        subreports: acc.subreports,
        subreport_depth: acc.max_depth,
        parameters: acc.parameters,
        formulas: acc.formulas,
        formula_errors: acc.formula_errors,
        likely_ufls: acc.likely_ufls.into_iter().collect(),
        charts: acc.charts,
        crosstabs: acc.crosstabs,
        maps: acc.maps,
        alerts: acc.alerts,
        olap_or_flash: acc.olap_or_flash,
        dynamic_images: acc.dynamic_images,
        pass_timing: acc.pass_timing.into_iter().collect(),
        non_pushed_selection: acc.non_pushed_selection,
        has_saved_data: report.has_saved_data,
        saved_data_rows: report.saved_data.as_ref().map(|s| s.rows.len()),
        unknown_records,
        coverage_complete,
    }
}

#[derive(Default)]
struct Metrics {
    tables: usize,
    servers: BTreeSet<String>,
    subreports: usize,
    max_depth: usize,
    parameters: usize,
    formulas: usize,
    formula_errors: usize,
    likely_ufls: BTreeSet<String>,
    charts: usize,
    crosstabs: usize,
    maps: usize,
    alerts: usize,
    olap_or_flash: usize,
    dynamic_images: usize,
    pass_timing: BTreeSet<String>,
    non_pushed_selection: usize,
}

fn collect_metrics(r: &Report, depth: usize, acc: &mut Metrics) {
    if depth > acc.max_depth {
        acc.max_depth = depth;
    }
    let dd = &r.data_definition;
    acc.tables += r.database.tables.len();
    for t in &r.database.tables {
        for (k, v) in &t.connection.attributes {
            let kl = k.to_ascii_lowercase();
            if (kl == "server" || kl == "dsn" || kl == "data source" || kl == "database")
                && !v.trim().is_empty()
            {
                acc.servers.insert(v.trim().to_string());
            }
        }
    }
    acc.parameters += dd.parameter_fields().count();
    acc.alerts += dd.alerts.len();

    let sql_exprs: Vec<(String, String)> = dd
        .sql_expression_fields()
        .map(|(fd, x)| (fd.name.clone(), x.text.clone()))
        .collect();
    let selection = dd.record_selection.as_ref().map(|f| f.0.as_str());
    if let Ok(q) = build_query_for_report(r, &sql_exprs, selection, &[], Dialect::Postgres) {
        acc.non_pushed_selection += q.not_pushed.len();
    }

    let custom_fns: HashSet<String> = dd
        .custom_functions
        .iter()
        .map(|c| c.name.to_ascii_lowercase())
        .collect();
    let val_ctx = if custom_fns.is_empty() {
        ValidationContext::default()
    } else {
        ValidationContext::default().with_functions(custom_fns.iter().cloned())
    };

    for fv in &dd.formula_variables {
        if fv.scope == FormulaVariableScope::Shared {
            acc.pass_timing.insert("Shared".to_string());
        }
    }

    for cf in &dd.custom_functions {
        if cf.text.trim().is_empty() {
            continue;
        }
        let syntax = match cf.syntax {
            FormulaSyntax::Crystal => Syntax::Crystal,
            FormulaSyntax::Basic => Syntax::Basic,
        };
        let (parsed, parse_diags) = rpt_formula::parse_custom_function(&cf.name, &cf.text, syntax);
        if parse_diags.iter().any(|d| d.severity == Severity::Error) {
            acc.formula_errors += 1;
        }
        if let Some(def) = parsed {
            let mut declared: HashSet<String> = def.params.iter().map(|p| p.name.clone()).collect();
            collect_declared_vars(&def.body, &mut declared);
            for p in &def.params {
                if let Some(default) = &p.default {
                    walk_ast(
                        default,
                        &custom_fns,
                        &declared,
                        &mut acc.likely_ufls,
                        &mut acc.pass_timing,
                    );
                }
            }
            walk_ast(
                &def.body,
                &custom_fns,
                &declared,
                &mut acc.likely_ufls,
                &mut acc.pass_timing,
            );
        }
    }

    let mut check_body = |body: &str, syntax: Syntax| {
        if body.trim().is_empty() {
            return;
        }
        acc.formulas += 1;
        let (ast, mut diags) = parse(body, syntax);
        diags.extend(validate(&ast, &val_ctx));
        if diags.iter().any(|d| d.severity == Severity::Error) {
            acc.formula_errors += 1;
        }
        let mut declared = HashSet::new();
        collect_declared_vars(&ast, &mut declared);
        walk_ast(
            &ast,
            &custom_fns,
            &declared,
            &mut acc.likely_ufls,
            &mut acc.pass_timing,
        );
    };

    if let Some(sel) = &dd.record_selection {
        check_body(&sel.0, Syntax::Crystal);
    }
    if let Some(gsel) = &dd.group_selection {
        check_body(&gsel.0, Syntax::Crystal);
    }
    for (_, ff) in dd.formula_fields() {
        let syntax = match ff.syntax {
            FormulaSyntax::Crystal => Syntax::Crystal,
            FormulaSyntax::Basic => Syntax::Basic,
        };
        check_body(&ff.text.0, syntax);
    }

    for area in &r.report_definition.areas {
        for (_, body) in &area.condition_formulas {
            check_body(body, Syntax::Crystal);
        }
        for sec in &area.sections {
            for (_, body) in &sec.condition_formulas {
                check_body(body, Syntax::Crystal);
            }
            for obj in &sec.objects {
                for (_, body) in &obj.format.condition_formulas {
                    check_body(body, Syntax::Crystal);
                }
                for (_, body) in &obj.border.condition_formulas {
                    check_body(body, Syntax::Crystal);
                }
                if let Some(f) = &obj.format.suppress.formula {
                    check_body(&f.0, Syntax::Crystal);
                }
                match &obj.kind {
                    ReportObjectKind::Field(f) => {
                        for (_, body) in &f.font_color.condition_formulas {
                            check_body(body, Syntax::Crystal);
                        }
                    }
                    ReportObjectKind::Text(t) => {
                        for (_, body) in &t.font_color.condition_formulas {
                            check_body(body, Syntax::Crystal);
                        }
                    }
                    ReportObjectKind::Chart(_) => acc.charts += 1,
                    ReportObjectKind::CrossTab(_) => acc.crosstabs += 1,
                    ReportObjectKind::Map(_) => acc.maps += 1,
                    ReportObjectKind::OlapGrid | ReportObjectKind::Flash => acc.olap_or_flash += 1,
                    ReportObjectKind::Picture(p) => {
                        if let Some(loc) = &p.location_formula {
                            if !loc.0.trim().is_empty() {
                                acc.dynamic_images += 1;
                                check_body(&loc.0, Syntax::Crystal);
                            }
                        } else if obj.format.condition_formulas.iter().any(|(k, b)| {
                            k.eq_ignore_ascii_case("Graphic_Location") && !b.trim().is_empty()
                        }) {
                            acc.dynamic_images += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    acc.subreports += r.subreports.len();
    for sub in &r.subreports {
        collect_metrics(&sub.report, depth + 1, acc);
    }
}

fn collect_declared_vars(node: &Node, vars: &mut HashSet<String>) {
    match &node.kind {
        NodeKind::Declare { names, init, .. } => {
            for n in names {
                vars.insert(n.to_ascii_lowercase());
            }
            if let Some(e) = init {
                collect_declared_vars(e, vars);
            }
        }
        NodeKind::Call { args, .. }
        | NodeKind::Array(args)
        | NodeKind::Seq(args)
        | NodeKind::Unparsed(args) => {
            for a in args {
                collect_declared_vars(a, vars);
            }
        }
        NodeKind::Index { base, index } => {
            collect_declared_vars(base, vars);
            collect_declared_vars(index, vars);
        }
        NodeKind::Unary { expr, .. } | NodeKind::Assign { value: expr, .. } => {
            collect_declared_vars(expr, vars);
        }
        NodeKind::Binary { left, right, .. } => {
            collect_declared_vars(left, vars);
            collect_declared_vars(right, vars);
        }
        NodeKind::If {
            cond,
            then,
            elifs,
            els,
        } => {
            collect_declared_vars(cond, vars);
            collect_declared_vars(then, vars);
            for (c, b) in elifs {
                collect_declared_vars(c, vars);
                collect_declared_vars(b, vars);
            }
            if let Some(e) = els {
                collect_declared_vars(e, vars);
            }
        }
        NodeKind::While { cond, body, .. } => {
            collect_declared_vars(cond, vars);
            collect_declared_vars(body, vars);
        }
        NodeKind::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            collect_declared_vars(from, vars);
            collect_declared_vars(to, vars);
            if let Some(s) = step {
                collect_declared_vars(s, vars);
            }
            collect_declared_vars(body, vars);
        }
        NodeKind::Number(_)
        | NodeKind::Str(_)
        | NodeKind::Bool(_)
        | NodeKind::DateLit(_)
        | NodeKind::Reference { .. }
        | NodeKind::Ident(_)
        | NodeKind::Exit(_)
        | NodeKind::Error
        | NodeKind::Empty => {}
    }
}

fn check_pass_directive(name: &str, pass_timing: &mut BTreeSet<String>) {
    match name.to_ascii_lowercase().as_str() {
        "beforereadingrecords" => {
            pass_timing.insert("BeforeReadingRecords".to_string());
        }
        "whilereadingrecords" => {
            pass_timing.insert("WhileReadingRecords".to_string());
        }
        "whileprintingrecords" => {
            pass_timing.insert("WhilePrintingRecords".to_string());
        }
        "evaluateafter" => {
            pass_timing.insert("EvaluateAfter".to_string());
        }
        _ => {}
    }
}

fn walk_ast(
    node: &Node,
    custom_fns: &HashSet<String>,
    declared_vars: &HashSet<String>,
    likely_ufls: &mut BTreeSet<String>,
    pass_timing: &mut BTreeSet<String>,
) {
    match &node.kind {
        NodeKind::Ident(name) => check_pass_directive(name, pass_timing),
        NodeKind::Call { name, args } => {
            check_pass_directive(name, pass_timing);
            let lower = name.to_ascii_lowercase();
            if !is_builtin(name) && !custom_fns.contains(&lower) && !declared_vars.contains(&lower)
            {
                likely_ufls.insert(name.clone());
            }
            for a in args {
                walk_ast(a, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
        }
        NodeKind::Declare { scope, init, .. } => {
            if *scope == VarScope::Shared {
                pass_timing.insert("Shared".to_string());
            }
            if let Some(e) = init {
                walk_ast(e, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
        }
        NodeKind::Array(items) | NodeKind::Seq(items) | NodeKind::Unparsed(items) => {
            for item in items {
                walk_ast(item, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
        }
        NodeKind::Index { base, index } => {
            walk_ast(base, custom_fns, declared_vars, likely_ufls, pass_timing);
            walk_ast(index, custom_fns, declared_vars, likely_ufls, pass_timing);
        }
        NodeKind::Unary { expr, .. } | NodeKind::Assign { value: expr, .. } => {
            walk_ast(expr, custom_fns, declared_vars, likely_ufls, pass_timing);
        }
        NodeKind::Binary { left, right, .. } => {
            walk_ast(left, custom_fns, declared_vars, likely_ufls, pass_timing);
            walk_ast(right, custom_fns, declared_vars, likely_ufls, pass_timing);
        }
        NodeKind::If {
            cond,
            then,
            elifs,
            els,
        } => {
            walk_ast(cond, custom_fns, declared_vars, likely_ufls, pass_timing);
            walk_ast(then, custom_fns, declared_vars, likely_ufls, pass_timing);
            for (c, b) in elifs {
                walk_ast(c, custom_fns, declared_vars, likely_ufls, pass_timing);
                walk_ast(b, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
            if let Some(e) = els {
                walk_ast(e, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
        }
        NodeKind::While { cond, body, .. } => {
            walk_ast(cond, custom_fns, declared_vars, likely_ufls, pass_timing);
            walk_ast(body, custom_fns, declared_vars, likely_ufls, pass_timing);
        }
        NodeKind::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            walk_ast(from, custom_fns, declared_vars, likely_ufls, pass_timing);
            walk_ast(to, custom_fns, declared_vars, likely_ufls, pass_timing);
            if let Some(s) = step {
                walk_ast(s, custom_fns, declared_vars, likely_ufls, pass_timing);
            }
            walk_ast(body, custom_fns, declared_vars, likely_ufls, pass_timing);
        }
        NodeKind::Number(_)
        | NodeKind::Str(_)
        | NodeKind::Bool(_)
        | NodeKind::DateLit(_)
        | NodeKind::Reference { .. }
        | NodeKind::Exit(_)
        | NodeKind::Error
        | NodeKind::Empty => {}
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn print_csv(rows: &[AuditRow]) {
    println!(
        "path,source_format,status,tables,servers,subreports,subreport_depth,parameters,formulas,\
         formula_errors,likely_ufls,charts,crosstabs,maps,alerts,olap_or_flash,dynamic_images,\
         pass_timing,non_pushed_selection,has_saved_data,saved_data_rows,unknown_records,\
         coverage_complete,error"
    );
    for r in rows {
        println!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            csv_escape(&r.path),
            r.source_format,
            r.status,
            r.tables,
            csv_escape(&r.servers.join(";")),
            r.subreports,
            r.subreport_depth,
            r.parameters,
            r.formulas,
            r.formula_errors,
            csv_escape(&r.likely_ufls.join(";")),
            r.charts,
            r.crosstabs,
            r.maps,
            r.alerts,
            r.olap_or_flash,
            r.dynamic_images,
            csv_escape(&r.pass_timing.join(";")),
            r.non_pushed_selection,
            r.has_saved_data,
            r.saved_data_rows.map(|n| n.to_string()).unwrap_or_default(),
            r.unknown_records,
            r.coverage_complete,
            csv_escape(r.error.as_deref().unwrap_or("")),
        );
    }
}

fn print_table(out: &AuditOutput) {
    let path_w = out
        .reports
        .iter()
        .map(|r| r.path.len())
        .max()
        .unwrap_or(10)
        .clamp(10, 48);
    println!(
        "{:<path_w$}  {:>3}  {:>4}  {:>4}  {:>4}  {:>4}  {:>3}  {:>7}  {:>5}  {:>4}",
        "REPORT", "TBL", "SUBS", "FORM", "ERRS", "UFLS", "VIZ", "SAVED", "DYN", "COV"
    );
    println!("{}", "-".repeat(path_w + 57));
    for r in &out.reports {
        let label = if r.path.len() > path_w {
            format!("...{}", &r.path[r.path.len() - (path_w - 3)..])
        } else {
            r.path.clone()
        };
        if r.status != "ok" {
            println!(
                "{:<path_w$}  ERROR: {}",
                label,
                r.error.as_deref().unwrap_or("decode failed")
            );
            continue;
        }
        let viz = r.charts + r.crosstabs + r.maps;
        let saved = if r.has_saved_data {
            r.saved_data_rows
                .map(|n| n.to_string())
                .unwrap_or_else(|| "yes".to_string())
        } else {
            "-".to_string()
        };
        let cov = if r.coverage_complete { "ok" } else { "part" };
        println!(
            "{:<path_w$}  {:>3}  {:>4}  {:>4}  {:>4}  {:>4}  {:>3}  {:>7}  {:>5}  {:>4}",
            label,
            r.tables,
            r.subreports,
            r.formulas,
            r.formula_errors,
            r.likely_ufls.len(),
            viz,
            saved,
            r.dynamic_images,
            cov
        );
    }
    println!();
    println!(
        "audit: {} report(s) scanned ({} ok, {} failed) — {} tables, {} subreports, {} formulas \
         ({} errors, {} report(s) with likely UFLs), {} charts, {} crosstabs, {} maps, {} dynamic \
         images, {} with pass-timing deps, {} with non-pushed selection",
        out.scanned,
        out.ok,
        out.failed,
        out.totals.tables,
        out.totals.subreports,
        out.totals.formulas,
        out.totals.formula_errors,
        out.totals.reports_with_ufls,
        out.totals.charts,
        out.totals.crosstabs,
        out.totals.maps,
        out.totals.dynamic_images,
        out.totals.reports_with_pass_timing,
        out.totals.reports_with_non_pushed_selection,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_scans_solstice_directory_and_reports_metrics() {
        let dir = rpt_test_support::fixture("tests/solstice/reports/hardware");
        let files = collect_report_files(&dir, false).expect("collect reports");
        assert!(
            files.len() >= 5,
            "expected hardware reports, got {}",
            files.len()
        );

        let rows: Vec<AuditRow> = files
            .iter()
            .map(|f| audit_one(f, f.file_name().unwrap().to_string_lossy().into_owned()))
            .collect();
        assert!(rows.iter().all(|r| r.status == "ok"));
        assert!(rows.iter().all(|r| r.coverage_complete));
        assert!(
            rows.iter().any(|r| r.crosstabs > 0),
            "expected invoice aging crosstab to be counted"
        );
        assert!(
            rows.iter().any(|r| r.subreports > 0),
            "expected customer statement subreport to be counted"
        );
    }

    #[test]
    fn audit_detects_ufls_pass_timing_and_dynamic_images_in_kdl() {
        let tmp = std::env::temp_dir().join(format!("rpt-cli-audit-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let kdl = tmp.join("probe.rpt.kdl");
        std::fs::write(
            &kdl,
            r#"report version=700 {
    page
    database {
        table orders alias=o {
            connection kind=sql
            column amount value-type=currency
        }
    }
    fields {
        formula F1 "WhilePrintingRecords;\nShared NumberVar x := BarcodeUfl({o.amount});\nx"
    }
    layout {
        area Details {
            section D1 height=480 {
                picture Img x=0 y=0 w=100 h=100 location-formula="\"a.png\""
            }
        }
    }
}
"#,
        )
        .unwrap();

        let row = audit_one(&kdl, "probe.rpt.kdl".into());
        assert_eq!(row.status, "ok");
        assert_eq!(row.likely_ufls, vec!["BarcodeUfl".to_string()]);
        assert!(row.pass_timing.iter().any(|s| s == "WhilePrintingRecords"));
        assert!(row.pass_timing.iter().any(|s| s == "Shared"));
        assert_eq!(row.dynamic_images, 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

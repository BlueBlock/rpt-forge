//! `diff` — semantic structural diff of two `.rpt` / `.rpt.kdl` reports, or data-row oracle
//! comparison of two CSV/TSV/JSON files with numeric tolerance.
//!
//! Designed for two real-world migration and maintenance loops:
//! 1. **Structural report diff** (`rpt diff <a> <b>`): compare any pair of `.rpt` and/or
//!    `.rpt.kdl` definitions across SQL, tables/links, parameters, selection formulas, formulas,
//!    custom functions, summaries, running totals, grouping/sorting, sections/objects, and
//!    recursive subreports.
//! 2. **Oracle data-row comparison** (`rpt diff --oracle <expected> <actual>`): compare ground-truth
//!    CSV, TSV, or JSON row exports (from `rpt-render --format csv|tsv|json-rows` or a modern target
//!    stack) with configurable numeric tolerance (`--tolerance 0.01`), exiting 0 on parity and 1 on
//!    mismatches for CI gates.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::model::{crosstab_measures, Report, ReportObject, ReportObjectKind};
use rpt_reader::Rpt;
use serde::Serialize;
use serde_json::Value;

use crate::sql::parse_dialect;
use crate::util::{print_json, truncate, CliError};

pub(crate) const HELP: &str = "\
rpt diff — semantic diff of two reports (.rpt / .rpt.kdl) or data-row oracles (CSV/TSV/JSON)

In default (report) mode, decodes two .rpt and/or .rpt.kdl files and compares their semantic
definitions across SQL, tables/links, parameters, selection formulas, formulas, custom functions,
summaries, running totals, grouping/sorting, layout sections/objects, and recursive subreports.

In --oracle mode, compares two tabular data-row files (CSV, TSV, or JSON rows — including
`rpt-render --format json-rows` output and flat JSON row arrays) row-by-row and cell-by-cell with
optional numeric tolerance for automated migration parity checks in CI.

USAGE:
    rpt diff <left.rpt|kdl> <right.rpt|kdl> [--dialect <d>] [--json]
    rpt diff --oracle <expected.csv|tsv|json> <actual.csv|tsv|json> [OPTIONS]

OPTIONS:
    --oracle               compare two CSV, TSV, or JSON data-row oracle files instead of reports
    --dialect <d>          SQL dialect for generated-query diff in report mode (default: postgres)
    --tolerance <float>    numeric tolerance for --oracle cell comparisons (e.g. 0.01); handles
                           currency symbols, thousands commas, percents, and (negatives)
    --delimiter <char|tab> explicit CSV delimiter for --oracle (default: auto from .tsv/.csv)
    --max-mismatches <N>   maximum cell mismatches to report in --oracle mode (default: 50)
    --json                 emit structured JSON output to stdout
    -h, --help             show this help

EXIT STATUS:
    0   inputs are equal (within --tolerance in --oracle mode)
    1   differences or mismatches found
    2   usage error

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
";

/// Options for `rpt diff`.
#[derive(Debug)]
pub(crate) struct DiffOpts {
    pub(crate) left: String,
    pub(crate) right: String,
    pub(crate) oracle: bool,
    pub(crate) dialect: Option<String>,
    pub(crate) tolerance: Option<f64>,
    pub(crate) delimiter: Option<u8>,
    pub(crate) max_mismatches: usize,
    pub(crate) json: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SemanticChange {
    scope: String,
    category: &'static str,
    item: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportDiffOutput {
    mode: &'static str,
    left: String,
    right: String,
    equal: bool,
    change_count: usize,
    changes_by_category: BTreeMap<&'static str, usize>,
    changes: Vec<SemanticChange>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OracleMismatch {
    row: usize,
    column: String,
    expected: String,
    actual: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OracleDiffOutput {
    mode: &'static str,
    expected: String,
    actual: String,
    equal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tolerance: Option<f64>,
    expected_rows: usize,
    actual_rows: usize,
    total_mismatches: usize,
    mismatches: Vec<OracleMismatch>,
    truncated: bool,
}

/// Run `rpt diff`. Returns `Ok(true)` when equal (exit 0) and `Ok(false)` when differences were
/// found (exit 1).
pub(crate) fn run(opts: &DiffOpts) -> Result<bool, CliError> {
    if opts.oracle {
        run_oracle_diff(opts)
    } else {
        let dialect = parse_dialect(opts.dialect.as_deref())?;
        run_report_diff(opts, dialect)
    }
}

/// Parse a `--delimiter` flag into a single ASCII byte.
pub(crate) fn parse_delimiter(raw: &str) -> Result<u8, String> {
    match raw.to_ascii_lowercase().as_str() {
        "tab" | "\\t" | "\t" => Ok(b'\t'),
        "comma" => Ok(b','),
        "semicolon" => Ok(b';'),
        "pipe" => Ok(b'|'),
        _ => {
            let bytes = raw.as_bytes();
            if bytes.len() == 1 && bytes[0].is_ascii() {
                Ok(bytes[0])
            } else {
                Err(format!(
                    "--delimiter expects a single ASCII character or 'tab'/'comma'/'semicolon'/'pipe', got '{raw}'"
                ))
            }
        }
    }
}

// ── Mode 1: Semantic Report Diff ─────────────────────────────────────────────────────────────────

fn load_report(path: &str) -> Result<Report, CliError> {
    let p = Path::new(path);
    let is_kdl = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("kdl"));
    if is_kdl {
        let text = std::fs::read_to_string(p)
            .map_err(|e| CliError::io(format!("cannot read `{path}`"), e))?;
        let base = p.parent().unwrap_or_else(|| Path::new(""));
        rpt_kdl::from_kdl_str_with_assets(&text, |rel| std::fs::read(base.join(rel)).ok())
            .map_err(|e| CliError::Migrate(format!("failed to parse KDL `{path}`: {e}")))
    } else {
        Ok(Rpt::open(p)?.report().clone())
    }
}

fn run_report_diff(opts: &DiffOpts, dialect: Dialect) -> Result<bool, CliError> {
    let left = load_report(&opts.left)?;
    let right = load_report(&opts.right)?;

    let mut changes = Vec::new();
    diff_scope("main", &left, &right, dialect, &mut changes);

    let mut by_cat: BTreeMap<&'static str, usize> = BTreeMap::new();
    for c in &changes {
        *by_cat.entry(c.category).or_default() += 1;
    }
    let equal = changes.is_empty();
    let out = ReportDiffOutput {
        mode: "report",
        left: opts.left.clone(),
        right: opts.right.clone(),
        equal,
        change_count: changes.len(),
        changes_by_category: by_cat,
        changes,
    };

    if opts.json {
        print_json(&out);
    } else if out.equal {
        println!(
            "diff: `{}` and `{}` are semantically identical",
            out.left, out.right
        );
    } else {
        println!(
            "diff: {} change(s) between `{}` and `{}`",
            out.change_count, out.left, out.right
        );
        for c in &out.changes {
            let sym = match c.kind {
                "added" => "+",
                "removed" => "-",
                _ => "~",
            };
            println!("  [{sym}] ({} / {}) {}", c.scope, c.category, c.item);
            if let Some(b) = &c.before {
                println!("        - {}", preview_inline(b));
            }
            if let Some(a) = &c.after {
                println!("        + {}", preview_inline(a));
            }
        }
    }

    Ok(equal)
}

fn preview_inline(s: &str) -> String {
    let single = s.replace('\r', "").replace('\n', "\\n");
    truncate(&single, 140)
}

fn diff_scalar(
    scope: &str,
    category: &'static str,
    item: &str,
    left: &str,
    right: &str,
    out: &mut Vec<SemanticChange>,
) {
    if left != right {
        out.push(SemanticChange {
            scope: scope.to_string(),
            category,
            item: item.to_string(),
            kind: if left.is_empty() {
                "added"
            } else if right.is_empty() {
                "removed"
            } else {
                "changed"
            },
            before: (!left.is_empty()).then(|| left.to_string()),
            after: (!right.is_empty()).then(|| right.to_string()),
        });
    }
}

fn diff_maps(
    scope: &str,
    category: &'static str,
    left: &BTreeMap<String, String>,
    right: &BTreeMap<String, String>,
    out: &mut Vec<SemanticChange>,
) {
    let keys: BTreeSet<&String> = left.keys().chain(right.keys()).collect();
    for k in keys {
        match (left.get(k), right.get(k)) {
            (Some(a), Some(b)) if a != b => out.push(SemanticChange {
                scope: scope.to_string(),
                category,
                item: k.clone(),
                kind: "changed",
                before: Some(a.clone()),
                after: Some(b.clone()),
            }),
            (Some(a), None) => out.push(SemanticChange {
                scope: scope.to_string(),
                category,
                item: k.clone(),
                kind: "removed",
                before: Some(a.clone()),
                after: None,
            }),
            (None, Some(b)) => out.push(SemanticChange {
                scope: scope.to_string(),
                category,
                item: k.clone(),
                kind: "added",
                before: None,
                after: Some(b.clone()),
            }),
            _ => {}
        }
    }
}

fn diff_scope(
    scope: &str,
    left: &Report,
    right: &Report,
    dialect: Dialect,
    out: &mut Vec<SemanticChange>,
) {
    // 1. Page & summary metadata
    diff_scalar(
        scope,
        "page",
        "title",
        &left.summary_info.title,
        &right.summary_info.title,
        out,
    );
    let page_sig = |r: &Report| {
        let po = &r.print_options;
        format!(
            "{:?} {:?} {}x{} margins({},{},{},{}) cols={:?}",
            po.paper_size,
            po.paper_orientation,
            po.content_width.0,
            po.content_height.0,
            po.margins.left.0,
            po.margins.right.0,
            po.margins.top.0,
            po.margins.bottom.0,
            po.multi_column.as_ref().map(|c| c.columns),
        )
    };
    diff_scalar(
        scope,
        "page",
        "setup",
        &page_sig(left),
        &page_sig(right),
        out,
    );

    // 2. Data sources & SQL
    let tables_map = |r: &Report| -> BTreeMap<String, String> {
        r.database
            .tables
            .iter()
            .map(|t| {
                let key = if t.alias.is_empty() {
                    t.name.clone()
                } else {
                    t.alias.clone()
                };
                let cols: Vec<&str> = t.data_fields.iter().map(|c| c.name.as_str()).collect();
                let val = format!(
                    "name={} qualified={:?} cols=[{}] cmd={:?}",
                    t.name,
                    t.qualified_name,
                    cols.join(","),
                    t.command_text
                );
                (key, val)
            })
            .collect()
    };
    diff_maps(scope, "sql", &tables_map(left), &tables_map(right), out);

    let links_sig = |r: &Report| -> String {
        let mut items: Vec<String> = r
            .database
            .links
            .iter()
            .map(|l| {
                format!(
                    "{}->{}:{:?}/{:?}({:?}={:?})",
                    l.source_table_alias,
                    l.target_table_alias,
                    l.join_kind,
                    l.operator,
                    l.source_fields,
                    l.target_fields
                )
            })
            .collect();
        items.sort();
        items.join("; ")
    };
    diff_scalar(
        scope,
        "sql",
        "links",
        &links_sig(left),
        &links_sig(right),
        out,
    );

    let gen_sql = |r: &Report| -> String {
        let sql_exprs: Vec<(String, String)> = r
            .data_definition
            .sql_expression_fields()
            .map(|(fd, x)| (fd.name.clone(), x.text.clone()))
            .collect();
        let sel = r
            .data_definition
            .record_selection
            .as_ref()
            .map(|f| f.0.as_str());
        build_query_for_report(r, &sql_exprs, sel, &[], dialect)
            .map(|q| q.sql)
            .unwrap_or_default()
    };
    diff_scalar(
        scope,
        "sql",
        "generatedSql",
        &gen_sql(left),
        &gen_sql(right),
        out,
    );

    let sql_expr_map = |r: &Report| -> BTreeMap<String, String> {
        r.data_definition
            .sql_expression_fields()
            .map(|(fd, x)| (format!("sqlExpr:{}", fd.name), x.text.clone()))
            .collect()
    };
    diff_maps(scope, "sql", &sql_expr_map(left), &sql_expr_map(right), out);

    // 3. Parameters
    let params_map = |r: &Report| -> BTreeMap<String, String> {
        r.data_definition
            .parameter_fields()
            .map(|(fd, p)| {
                let defs: Vec<&str> = p.default_values.iter().map(|v| v.value.as_str()).collect();
                let val = format!(
                    "kind={:?} range={:?} multi={} opt={} prompt={:?} defaults=[{}]",
                    p.value_kind,
                    p.discrete_or_range_kind,
                    p.allow_multiple_values,
                    p.optional_prompt,
                    p.prompt_text,
                    defs.join(",")
                );
                (fd.name.clone(), val)
            })
            .collect()
    };
    diff_maps(
        scope,
        "parameters",
        &params_map(left),
        &params_map(right),
        out,
    );

    // 4. Selection formulas, formula fields, and custom functions
    fn opt_formula(f: &Option<rpt_reader::model::Formula>) -> &str {
        f.as_ref().map(|x| x.0.as_str()).unwrap_or("")
    }
    diff_scalar(
        scope,
        "formulas",
        "recordSelection",
        opt_formula(&left.data_definition.record_selection),
        opt_formula(&right.data_definition.record_selection),
        out,
    );
    diff_scalar(
        scope,
        "formulas",
        "groupSelection",
        opt_formula(&left.data_definition.group_selection),
        opt_formula(&right.data_definition.group_selection),
        out,
    );
    diff_scalar(
        scope,
        "formulas",
        "savedDataFilter",
        opt_formula(&left.data_definition.saved_data_filter),
        opt_formula(&right.data_definition.saved_data_filter),
        out,
    );

    let formulas_map = |r: &Report| -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for (fd, ff) in r.data_definition.formula_fields() {
            m.insert(
                format!("@{}", fd.name),
                format!("[{:?}/{:?}] {}", ff.syntax, ff.null_treatment, ff.text.0),
            );
        }
        for cf in &r.data_definition.custom_functions {
            m.insert(
                format!("fn:{}", cf.name),
                format!("[{:?}] {}", cf.syntax, cf.text),
            );
        }
        m
    };
    diff_maps(
        scope,
        "formulas",
        &formulas_map(left),
        &formulas_map(right),
        out,
    );

    // 5. Summaries, running totals, groups, sorts
    let logic_map = |r: &Report| -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for (fd, sf) in r.data_definition.summary_fields() {
            m.insert(
                format!("summary:{}", fd.name),
                format!(
                    "{:?}({}) group={:?} pct={}",
                    sf.operation, sf.summarized_field, sf.group_index, sf.is_percentage_summary
                ),
            );
        }
        for (fd, rt) in r.data_definition.running_total_fields() {
            m.insert(
                format!("runningTotal:{}", fd.name),
                format!(
                    "{:?}({}) eval={:?} reset={:?} on={}",
                    rt.operation, rt.summarized_field, rt.evaluation, rt.reset, rt.on_change_field
                ),
            );
        }
        for (i, g) in r.data_definition.groups.iter().enumerate() {
            m.insert(
                format!("group:{}", i + 1),
                format!(
                    "on={} dir={:?} sort={} date={:?} keep={} repeat={} topN={:?}",
                    g.condition_field,
                    g.sort.direction,
                    g.sort.field,
                    g.date_condition.as_ref().map(|c| c.token()),
                    g.area_format.keep_group_together,
                    g.area_format.repeat_group_header,
                    g.sort.topn.as_ref().map(|t| t.number_of_groups)
                ),
            );
        }
        let sorts: Vec<String> = r
            .data_definition
            .record_sorts
            .iter()
            .map(|s| format!("{}({:?})", s.field, s.direction))
            .collect();
        if !sorts.is_empty() {
            m.insert("recordSorts".to_string(), sorts.join(", "));
        }
        m
    };
    diff_maps(scope, "grouping", &logic_map(left), &logic_map(right), out);

    // 6. Layout (sections & objects)
    let layout_map = |r: &Report| -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for area in &r.report_definition.areas {
            for sec in &area.sections {
                let sec_key = format!("section:{:?}/{}", area.kind, sec.name);
                m.insert(
                    sec_key,
                    format!(
                        "h={} suppress={} blank={} underlay={} keep={} npb={} npa={} conds={:?}",
                        sec.height.0,
                        sec.format.base.suppress,
                        sec.format.suppress_if_blank,
                        sec.format.underlay_section,
                        sec.format.base.keep_together,
                        sec.format.base.new_page_before,
                        sec.format.base.new_page_after,
                        sec.condition_formulas
                    ),
                );
                for (idx, obj) in sec.objects.iter().enumerate() {
                    let obj_id = if obj.name.is_empty() {
                        format!("#{idx}")
                    } else {
                        obj.name.clone()
                    };
                    m.insert(
                        format!("object:{}/{}", sec.name, obj_id),
                        object_sig(r, obj),
                    );
                }
            }
        }
        m
    };
    diff_maps(scope, "layout", &layout_map(left), &layout_map(right), out);

    // 7. Subreports (recursive by name)
    let left_subs: BTreeMap<String, &Report> = left
        .subreports
        .iter()
        .map(|s| (s.name.clone(), s.report.as_ref()))
        .collect();
    let right_subs: BTreeMap<String, &Report> = right
        .subreports
        .iter()
        .map(|s| (s.name.clone(), s.report.as_ref()))
        .collect();
    let sub_names: BTreeSet<&String> = left_subs.keys().chain(right_subs.keys()).collect();
    for name in sub_names {
        match (left_subs.get(name), right_subs.get(name)) {
            (Some(a), Some(b)) => {
                let child_scope = format!("{scope}/subreport:{name}");
                diff_scope(&child_scope, a, b, dialect, out);
            }
            (Some(_), None) => out.push(SemanticChange {
                scope: scope.to_string(),
                category: "subreports",
                item: name.clone(),
                kind: "removed",
                before: Some(name.clone()),
                after: None,
            }),
            (None, Some(_)) => out.push(SemanticChange {
                scope: scope.to_string(),
                category: "subreports",
                item: name.clone(),
                kind: "added",
                before: None,
                after: Some(name.clone()),
            }),
            (None, None) => {}
        }
    }
}

fn object_sig(r: &Report, obj: &ReportObject) -> String {
    let b = &obj.bounds;
    let detail = match &obj.kind {
        ReportObjectKind::Field(f) => format!("Field({} {:?})", f.data_source, f.value_type),
        ReportObjectKind::Text(t) => format!("Text({:?})", t.display),
        ReportObjectKind::FieldHeading(h) => {
            format!("FieldHeading({}: {:?})", h.field_object_name, h.text)
        }
        ReportObjectKind::Line(_) => "Line".to_string(),
        ReportObjectKind::Box(_) => "Box".to_string(),
        ReportObjectKind::Picture(p) => format!(
            "Picture(embedded={}B loc={:?})",
            p.data.len(),
            p.location_formula.as_ref().map(|f| &f.0)
        ),
        ReportObjectKind::Subreport(sr) => {
            format!("Subreport({} links={})", sr.subreport_name, sr.links.len())
        }
        ReportObjectKind::BlobField(bf) => format!("BlobField({})", bf.data_source),
        ReportObjectKind::Chart(c) => format!(
            "Chart({:?} title={:?} data={:?} cat={:?})",
            c.definition.graph_type, c.definition.title, c.data_refs, c.category_refs
        ),
        ReportObjectKind::CrossTab(ct) => {
            let rows: Vec<&str> = ct
                .rows
                .iter()
                .filter(|d| !d.field_ref.is_empty())
                .map(|d| d.field_ref.as_str())
                .collect();
            let cols: Vec<&str> = ct
                .columns
                .iter()
                .filter(|d| !d.field_ref.is_empty())
                .map(|d| d.field_ref.as_str())
                .collect();
            let measures: Vec<String> = crosstab_measures(r)
                .into_iter()
                .map(|m| format!("{:?}({})", m.operation, m.field))
                .collect();
            format!("CrossTab(rows={rows:?} cols={cols:?} measures={measures:?})")
        }
        ReportObjectKind::Map(m) => {
            format!(
                "Map(geo={} title={:?} data={:?})",
                m.geographic_field, m.title, m.data_refs
            )
        }
        ReportObjectKind::OlapGrid => "OlapGrid".to_string(),
        ReportObjectKind::Flash => "Flash".to_string(),
        ReportObjectKind::Deferred(code) => format!("Deferred(0x{code:04x})"),
        ReportObjectKind::Unknown => "Unknown".to_string(),
    };
    format!(
        "{detail} rect=({},{},{}x{}) suppress={:?}/{:?} conds={:?}",
        b.left.0,
        b.top.0,
        b.width.0,
        b.height.0,
        obj.format.suppress.value,
        obj.format.suppress.formula.as_ref().map(|f| &f.0),
        obj.format.condition_formulas
    )
}

// ── Mode 2: Data-Row Oracle Diff ─────────────────────────────────────────────────────────────────

struct OracleTable {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn run_oracle_diff(opts: &DiffOpts) -> Result<bool, CliError> {
    let expected = load_oracle_table(&opts.left, opts.delimiter)?;
    let actual = load_oracle_table(&opts.right, opts.delimiter)?;

    let mut mismatches = Vec::new();
    let mut total_mismatches = 0usize;
    let mut push_mismatch = |row: usize, column: String, exp: String, act: String| {
        total_mismatches += 1;
        if mismatches.len() < opts.max_mismatches {
            mismatches.push(OracleMismatch {
                row,
                column,
                expected: exp,
                actual: act,
            });
        }
    };

    if !expected.headers.is_empty() || !actual.headers.is_empty() {
        let max_h = expected.headers.len().max(actual.headers.len());
        for c in 0..max_h {
            let e = expected.headers.get(c).map(String::as_str).unwrap_or("");
            let a = actual.headers.get(c).map(String::as_str).unwrap_or("");
            if e != a {
                push_mismatch(0, format!("header[{c}]"), e.to_string(), a.to_string());
            }
        }
    }

    let max_rows = expected.rows.len().max(actual.rows.len());
    for r in 0..max_rows {
        let e_row = expected.rows.get(r);
        let a_row = actual.rows.get(r);
        match (e_row, a_row) {
            (Some(er), Some(ar)) => {
                let max_cols = er.len().max(ar.len());
                for c in 0..max_cols {
                    let ev = er.get(c).map(String::as_str).unwrap_or("");
                    let av = ar.get(c).map(String::as_str).unwrap_or("");
                    if !cells_equal(ev, av, opts.tolerance) {
                        let col_name = expected
                            .headers
                            .get(c)
                            .filter(|h| !h.is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("col[{c}]"));
                        push_mismatch(r + 1, col_name, ev.to_string(), av.to_string());
                    }
                }
            }
            (Some(er), None) => {
                push_mismatch(
                    r + 1,
                    "<row>".to_string(),
                    er.join(" | "),
                    "<missing row>".to_string(),
                );
            }
            (None, Some(ar)) => {
                push_mismatch(
                    r + 1,
                    "<row>".to_string(),
                    "<missing row>".to_string(),
                    ar.join(" | "),
                );
            }
            (None, None) => {}
        }
    }

    let equal = total_mismatches == 0;
    let out = OracleDiffOutput {
        mode: "oracle",
        expected: opts.left.clone(),
        actual: opts.right.clone(),
        equal,
        tolerance: opts.tolerance,
        expected_rows: expected.rows.len(),
        actual_rows: actual.rows.len(),
        total_mismatches,
        truncated: total_mismatches > mismatches.len(),
        mismatches,
    };

    if opts.json {
        print_json(&out);
    } else if out.equal {
        let tol_note = out
            .tolerance
            .map(|t| format!(" (tolerance {t})"))
            .unwrap_or_default();
        println!(
            "diff --oracle: MATCH — {} row(s) compared between `{}` and `{}`{tol_note}",
            out.expected_rows, out.expected, out.actual
        );
    } else {
        println!(
            "diff --oracle: MISMATCH — {} difference(s) (expected {} row(s), actual {} row(s))",
            out.total_mismatches, out.expected_rows, out.actual_rows
        );
        for m in &out.mismatches {
            println!(
                "  row {} [{}]: expected {:?}, got {:?}",
                m.row, m.column, m.expected, m.actual
            );
        }
        if out.truncated {
            println!(
                "  ... and {} more mismatch(es) (pass --max-mismatches to show more)",
                out.total_mismatches - out.mismatches.len()
            );
        }
    }

    Ok(equal)
}

fn cells_equal(expected: &str, actual: &str, tolerance: Option<f64>) -> bool {
    let e = expected.trim();
    let a = actual.trim();
    if e == a {
        return true;
    }
    if let Some(tol) = tolerance {
        if let (Some(en), Some(an)) = (parse_oracle_number(e), parse_oracle_number(a)) {
            return (en - an).abs() <= tol;
        }
    }
    false
}

/// Parse plain or report-formatted numeric values (e.g. `$1,234.50`, `(42.00)`, `95.2%`) for
/// numeric-tolerance oracle comparisons.
fn parse_oracle_number(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (negative, inner) = if s.starts_with('(') && s.ends_with(')') && s.len() >= 2 {
        (true, s[1..s.len() - 1].trim())
    } else {
        (false, s)
    };
    let stripped = inner
        .trim_start_matches(['$', '€', '£', '¥', ' '])
        .trim_end_matches(['%', '$', '€', '£', '¥', ' '])
        .replace(',', "");
    if stripped.is_empty() {
        return None;
    }
    let val: f64 = stripped.parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    Some(if negative { -val.abs() } else { val })
}

fn load_oracle_table(path: &str, explicit_delim: Option<u8>) -> Result<OracleTable, CliError> {
    let p = Path::new(path);
    let raw = std::fs::read_to_string(p)
        .map_err(|e| CliError::io(format!("cannot read oracle `{path}`"), e))?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);

    let is_json = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        || (explicit_delim.is_none()
            && matches!(text.trim_start().as_bytes().first(), Some(b'[' | b'{')));

    if is_json {
        return parse_json_oracle(path, text);
    }

    let delim = explicit_delim.unwrap_or_else(|| {
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("tsv"))
        {
            b'\t'
        } else {
            b','
        }
    });
    let mut rows = parse_delimited(text, delim);
    if rows.is_empty() {
        return Ok(OracleTable {
            headers: Vec::new(),
            rows: Vec::new(),
        });
    }
    // Keep all rows as data rows (rpt-render CSV/TSV emits visual rows directly without assuming
    // row 0 is always a unique SQL header).
    let headers = Vec::new();
    // Drop trailing empty line if present.
    while rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty()) {
        rows.pop();
    }
    Ok(OracleTable { headers, rows })
}

fn parse_json_oracle(path: &str, text: &str) -> Result<OracleTable, CliError> {
    let val: Value = serde_json::from_str(text)
        .map_err(|e| CliError::usage(format!("invalid JSON oracle `{path}`: {e}")))?;
    let Some(arr) = val.as_array() else {
        return Err(CliError::usage(format!(
            "JSON oracle `{path}` must be a top-level JSON array of rows"
        )));
    };
    if arr.is_empty() {
        return Ok(OracleTable {
            headers: Vec::new(),
            rows: Vec::new(),
        });
    }

    // Shape 1: `rpt-render --format json-rows` (`ExtractedRow[]` carrying `"cells": [{"text": ...}]`).
    if arr
        .iter()
        .all(|item| item.get("cells").and_then(Value::as_array).is_some())
    {
        let rows = arr
            .iter()
            .map(|item| {
                item["cells"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| {
                        c.get("text")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| json_cell_to_string(c))
                    })
                    .collect()
            })
            .collect();
        return Ok(OracleTable {
            headers: Vec::new(),
            rows,
        });
    }

    // Shape 2: Flat array of row objects (`[{"col": val, ...}, ...]`).
    if arr.iter().all(Value::is_object) {
        let mut keys = BTreeSet::new();
        for item in arr {
            if let Some(obj) = item.as_object() {
                for k in obj.keys() {
                    keys.insert(k.clone());
                }
            }
        }
        let headers: Vec<String> = keys.into_iter().collect();
        let rows = arr
            .iter()
            .map(|item| {
                let obj = item.as_object().unwrap();
                headers
                    .iter()
                    .map(|k| obj.get(k).map(json_cell_to_string).unwrap_or_default())
                    .collect()
            })
            .collect();
        return Ok(OracleTable { headers, rows });
    }

    // Shape 3: Array of arrays (`[["a", "b"], [1, 2]]`).
    if arr.iter().all(Value::is_array) {
        let rows = arr
            .iter()
            .map(|item| {
                item.as_array()
                    .unwrap()
                    .iter()
                    .map(json_cell_to_string)
                    .collect()
            })
            .collect();
        return Ok(OracleTable {
            headers: Vec::new(),
            rows,
        });
    }

    Err(CliError::usage(format!(
        "unsupported JSON oracle shape in `{path}`; expected ExtractedRow[], object[], or array[]"
    )))
}

fn json_cell_to_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// Minimal RFC 4180 CSV/TSV parser supporting quoted fields, `""` escapes, and CRLF/LF line endings.
fn parse_delimited(text: &str, delim: u8) -> Vec<Vec<String>> {
    let delim_ch = delim as char;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
        } else if ch == '"' && cell.is_empty() {
            in_quotes = true;
        } else if ch == delim_ch {
            row.push(std::mem::take(&mut cell));
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else if ch == '\n' {
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else {
            cell.push(ch);
        }
    }

    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_diff_detects_identical_and_changed_kdl_definitions() {
        let tmp = std::env::temp_dir().join(format!("rpt-cli-diff-rpt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let base = tmp.join("base.rpt.kdl");
        let modified = tmp.join("modified.rpt.kdl");
        let kdl_a = r#"report version=700 {
    info title="Invoice Summary"
    page
    database {
        table orders alias=o {
            connection kind=sql
            column amount value-type=currency
        }
    }
    fields {
        formula Total "{o.amount} * 1.05"
    }
    layout {
        area Details {
            section D1 height=480 {
                field F1 x=0 y=0 w=1440 h=240 src="{@Total}"
            }
        }
    }
}
"#;
        let kdl_b = kdl_a
            .replace("Invoice Summary", "Invoice Summary v2")
            .replace("1.05", "1.08");
        std::fs::write(&base, kdl_a).unwrap();
        std::fs::write(&modified, kdl_b).unwrap();

        let eq = run(&DiffOpts {
            left: base.display().to_string(),
            right: base.display().to_string(),
            oracle: false,
            dialect: None,
            tolerance: None,
            delimiter: None,
            max_mismatches: 50,
            json: true,
        })
        .expect("identical diff ok");
        assert!(eq, "identical report must compare equal");

        let neq = run(&DiffOpts {
            left: base.display().to_string(),
            right: modified.display().to_string(),
            oracle: false,
            dialect: None,
            tolerance: None,
            delimiter: None,
            max_mismatches: 50,
            json: true,
        })
        .expect("changed diff ok");
        assert!(!neq, "modified report must detect differences");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn oracle_diff_supports_csv_json_rows_and_numeric_tolerance() {
        let tmp = std::env::temp_dir().join(format!("rpt-cli-diff-oracle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // CSV with formatted currency and accounting negative within tolerance 0.01.
        let csv_a = tmp.join("a.csv");
        let csv_b = tmp.join("b.csv");
        std::fs::write(&csv_a, "North,\"$1,234.50\",\"(42.00)\"\n").unwrap();
        std::fs::write(&csv_b, "North,\"$1,234.51\",\"-42.00\"\n").unwrap();

        let strict = run(&DiffOpts {
            left: csv_a.display().to_string(),
            right: csv_b.display().to_string(),
            oracle: true,
            dialect: None,
            tolerance: None,
            delimiter: None,
            max_mismatches: 50,
            json: true,
        })
        .unwrap();
        assert!(!strict, "without tolerance, $1,234.50 != $1,234.51");

        let tolerant = run(&DiffOpts {
            left: csv_a.display().to_string(),
            right: csv_b.display().to_string(),
            oracle: true,
            dialect: None,
            tolerance: Some(0.011),
            delimiter: None,
            max_mismatches: 50,
            json: true,
        })
        .unwrap();
        assert!(tolerant, "within tolerance 0.011, rows must match");

        // ExtractedRow[] JSON (rpt-render --format json-rows) shape.
        let json_a = tmp.join("a.json");
        let json_b = tmp.join("b.json");
        std::fs::write(
            &json_a,
            r#"[{"page":1,"section":"Details","top_twips":100,"cells":[{"text":"Solar","left_twips":0},{"text":"100.00","left_twips":1000}]}]"#,
        )
        .unwrap();
        std::fs::write(
            &json_b,
            r#"[{"page":1,"section":"Details","top_twips":100,"cells":[{"text":"Solar","left_twips":0},{"text":"100.004","left_twips":1000}]}]"#,
        )
        .unwrap();

        let json_ok = run(&DiffOpts {
            left: json_a.display().to_string(),
            right: json_b.display().to_string(),
            oracle: true,
            dialect: None,
            tolerance: Some(0.01),
            delimiter: None,
            max_mismatches: 50,
            json: true,
        })
        .unwrap();
        assert!(json_ok);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

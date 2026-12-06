//! Recursive cross-report search (`search_reports`).
//!
//! Walks every `.rpt` under a directory, caches decodes via [`ReportCache`], and searches across
//! SQL commands/expressions, formulas, database fields, text objects, parameters, and tables.

use rpt_reader::model::{Report, ReportObjectKind};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cache::{collect_rpt_files, resolve_dir_path, ReportCache, ToolError};
use crate::tools::{opt_str, opt_usize, req_str};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    All,
    Sql,
    Formulas,
    Fields,
    Text,
    Parameters,
    Tables,
}

impl SearchScope {
    fn parse(raw: Option<&str>) -> Result<(Self, &'static str), ToolError> {
        match raw.unwrap_or("all").to_ascii_lowercase().as_str() {
            "all" => Ok((Self::All, "all")),
            "sql" => Ok((Self::Sql, "sql")),
            "formulas" => Ok((Self::Formulas, "formulas")),
            "fields" => Ok((Self::Fields, "fields")),
            "text" => Ok((Self::Text, "text")),
            "parameters" => Ok((Self::Parameters, "parameters")),
            "tables" => Ok((Self::Tables, "tables")),
            other => Err(ToolError::msg(format!(
                "unknown search scope `{other}`; expected all, sql, formulas, fields, text, parameters, or tables"
            ))),
        }
    }

    fn includes(self, target: Self) -> bool {
        self == Self::All || self == target
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    #[serde(skip_serializing_if = "Option::is_none")]
    subreport: Option<String>,
    category: &'static str,
    location: String,
    snippet: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileResult {
    path: String,
    hits: Vec<SearchHit>,
}

/// `search_reports` — recursively search `.rpt` files under `dir` for a case-insensitive substring.
pub fn search_reports(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let dir_arg = req_str(args, "dir")?;
    let query = req_str(args, "query")?;
    if query.is_empty() {
        return Err(ToolError::msg("`query` must not be empty"));
    }
    let (scope, scope_label) = SearchScope::parse(opt_str(args, "scope")?)?;
    let max_results = opt_usize(args, "maxResults")?.unwrap_or(100).clamp(1, 500);

    let dir = resolve_dir_path(dir_arg)?;
    let files = collect_rpt_files(&dir);
    let needle = query.to_lowercase();

    let mut results = Vec::new();
    let mut failed = Vec::new();
    let mut total_hits = 0usize;
    let mut returned_hits = 0usize;

    for file in &files {
        let path_str = file.display().to_string();
        match cache.load(&path_str) {
            Ok(cached) => {
                let mut hits = Vec::new();
                search_report(cached.rpt.report(), None, &needle, scope, &mut hits);
                if !hits.is_empty() {
                    total_hits += hits.len();
                    let remaining = max_results.saturating_sub(returned_hits);
                    if remaining > 0 {
                        hits.truncate(remaining);
                        returned_hits += hits.len();
                        results.push(FileResult {
                            path: cached.path.display().to_string(),
                            hits,
                        });
                    }
                }
            }
            Err(err) => {
                failed.push(json!({
                    "path": path_str,
                    "error": err.to_string(),
                }));
            }
        }
    }

    Ok(json!({
        "dir": dir.display().to_string(),
        "query": query,
        "scope": scope_label,
        "scanned": files.len(),
        "totalHits": total_hits,
        "returnedHits": returned_hits,
        "truncated": total_hits > returned_hits,
        "failedToRead": failed,
        "results": results,
    }))
}

fn search_report(
    report: &Report,
    subreport: Option<&str>,
    needle: &str,
    scope: SearchScope,
    hits: &mut Vec<SearchHit>,
) {
    let sub_owned = || subreport.map(str::to_string);

    let mut check = |category: &'static str, location: String, text: &str| {
        if let Some(snippet) = match_snippet(text, needle) {
            hits.push(SearchHit {
                subreport: sub_owned(),
                category,
                location,
                snippet,
            });
        }
    };

    if scope.includes(SearchScope::Tables) {
        for t in &report.database.tables {
            let label = format!("{} ({})", t.alias, t.name);
            check("table", t.alias.clone(), &label);
            if let Some(qn) = &t.qualified_name {
                check("table", t.alias.clone(), qn);
            }
        }
    }

    if scope.includes(SearchScope::Sql) {
        for t in &report.database.tables {
            if let Some(sql) = &t.command_text {
                check("commandSql", t.alias.clone(), sql);
            }
        }
        for (fd, expr) in report.data_definition.sql_expression_fields() {
            check("sqlExpression", fd.name.clone(), &expr.text);
        }
    }

    if scope.includes(SearchScope::Fields) {
        for t in &report.database.tables {
            for col in &t.data_fields {
                let full = format!("{}.{}", t.alias, col.name);
                check("databaseField", full.clone(), &full);
            }
        }
    }

    if scope.includes(SearchScope::Parameters) {
        for (fd, pf) in report.data_definition.parameter_fields() {
            check("parameter", fd.name.clone(), &fd.name);
            if let Some(prompt) = &pf.prompt_text {
                check("parameterPrompt", fd.name.clone(), prompt);
            }
        }
    }

    if scope.includes(SearchScope::Formulas) {
        let dd = &report.data_definition;
        for (fd, ff) in dd.formula_fields() {
            check("formulaName", fd.name.clone(), &fd.name);
            check("formula", fd.name.clone(), &ff.text.0);
        }
        if let Some(sel) = &dd.record_selection {
            check("recordSelection", "RecordSelectionFormula".into(), &sel.0);
        }
        if let Some(sel) = &dd.group_selection {
            check("groupSelection", "GroupSelectionFormula".into(), &sel.0);
        }
        if let Some(sel) = &dd.saved_data_filter {
            check("savedDataFilter", "SavedDataFilter".into(), &sel.0);
        }
        for cf in &dd.custom_functions {
            check("customFunction", cf.name.clone(), &cf.text);
        }
        for alert in &dd.alerts {
            check("alertCondition", alert.name.clone(), &alert.condition.0);
            if let Some(msg) = &alert.message_formula {
                check("alertMessage", alert.name.clone(), &msg.0);
            }
        }
        for area in &report.report_definition.areas {
            for section in &area.sections {
                for (k, v) in &section.condition_formulas {
                    check("sectionCondition", format!("{}.{k}", section.name), v);
                }
            }
        }
        for obj in report.objects() {
            for (k, v) in &obj.format.condition_formulas {
                check("objectCondition", format!("{}.{k}", obj.name), v);
            }
            for (k, v) in &obj.border.condition_formulas {
                check("borderCondition", format!("{}.{k}", obj.name), v);
            }
        }
    }

    if scope.includes(SearchScope::Text) {
        for area in &report.report_definition.areas {
            for section in &area.sections {
                for obj in &section.objects {
                    match &obj.kind {
                        ReportObjectKind::Text(t) => {
                            check(
                                "textObject",
                                format!("{}/{}", section.name, obj.name),
                                &t.display,
                            );
                        }
                        ReportObjectKind::FieldHeading(h) => {
                            check(
                                "fieldHeading",
                                format!("{}/{}", section.name, obj.name),
                                &h.text,
                            );
                        }
                        ReportObjectKind::Field(f) => {
                            check(
                                "fieldObject",
                                format!("{}/{}", section.name, obj.name),
                                &f.data_source,
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    for sub in &report.subreports {
        let next_name = match subreport {
            Some(parent) => format!("{parent}/{}", sub.name),
            None => sub.name.clone(),
        };
        search_report(&sub.report, Some(&next_name), needle, scope, hits);
    }
}

/// Find `needle` (already lowercase) inside `haystack` (case-insensitively) and return a bounded
/// excerpt centered around the first match.
fn match_snippet(haystack: &str, needle: &str) -> Option<String> {
    if haystack.is_empty() {
        return None;
    }
    let lower = haystack.to_lowercase();
    let byte_idx = lower.find(needle)?;

    // Map match range using char counts so slicing never splits a multi-byte UTF-8 character even
    // when lowercasing changes byte length.
    let match_char_start = lower[..byte_idx].chars().count();
    let match_char_len = needle.chars().count();

    let chars: Vec<char> = haystack.chars().collect();
    if match_char_start >= chars.len() {
        return Some(haystack.chars().take(160).collect());
    }
    let start = match_char_start.saturating_sub(50);
    let end = (match_char_start + match_char_len + 90).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    Some(out.replace('\r', ""))
}

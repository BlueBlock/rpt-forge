//! Formula static checking (`check_formulas`) and ad-hoc evaluation (`eval_formula`) powered by
//! `rpt-formula`.

use rpt_formula::eval::{eval, MapContext, Value as FormulaValue};
use rpt_formula::{parse, validate_str, RefKind, Severity, Syntax, ValidationContext};
use rpt_reader::model::{FieldKindData, FormulaSyntax, Report, ReportObjectKind};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cache::{ReportCache, ToolError};
use crate::tools::{opt_bool, opt_str, req_str};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Finding {
    #[serde(skip_serializing_if = "String::is_empty")]
    subreport: String,
    formula: String,
    severity: &'static str,
    message: String,
    start: usize,
    end: usize,
    excerpt: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckedFormula {
    #[serde(skip_serializing_if = "String::is_empty")]
    subreport: String,
    formula: String,
    kind: &'static str,
    syntax: &'static str,
    lines: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    empty: bool,
    errors: usize,
    warnings: usize,
}

/// `check_formulas` — parse and semantically validate every formula in a `.rpt` (main report and
/// all nested subreports), without a database or render.
pub fn check_formulas(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let include_source = opt_bool(args, "includeSource")?.unwrap_or(false);
    let cached = cache.load(path_arg)?;

    let mut findings = Vec::new();
    let mut formulas = Vec::new();
    walk_report(
        cached.rpt.report(),
        "",
        include_source,
        &mut findings,
        &mut formulas,
    );

    findings.dedup_by(|a, b| {
        (&a.subreport, a.severity, &a.formula, &a.message, a.start)
            == (&b.subreport, b.severity, &b.formula, &b.message, b.start)
    });

    for f in &mut formulas {
        for diag in &findings {
            if diag.subreport == f.subreport && diag.formula == f.formula {
                match diag.severity {
                    "error" => f.errors += 1,
                    _ => f.warnings += 1,
                }
            }
        }
    }

    let checked = formulas.iter().filter(|f| !f.empty).count();
    let empty = formulas.len() - checked;
    let errors = findings.iter().filter(|f| f.severity == "error").count();
    let warnings = findings.len() - errors;

    Ok(json!({
        "path": cached.path.display().to_string(),
        "ok": errors == 0,
        "checked": checked,
        "empty": empty,
        "errors": errors,
        "warnings": warnings,
        "formulas": formulas,
        "findings": findings,
    }))
}

fn walk_report(
    report: &Report,
    subreport: &str,
    include_source: bool,
    findings: &mut Vec<Finding>,
    formulas: &mut Vec<CheckedFormula>,
) {
    let dd = &report.data_definition;
    let mut check = |label: String, body: &str, syntax: Syntax, kind: &'static str| {
        let empty = body.trim().is_empty();
        if empty && kind != "formula-field" {
            return;
        }
        formulas.push(CheckedFormula {
            subreport: subreport.to_string(),
            formula: label.clone(),
            kind,
            syntax: match syntax {
                Syntax::Basic => "basic",
                Syntax::Crystal => "crystal",
            },
            lines: if empty {
                0
            } else {
                body.lines().count().max(1)
            },
            body: include_source.then(|| body.to_string()),
            empty,
            errors: 0,
            warnings: 0,
        });
        if empty {
            return;
        }
        let ctx = ValidationContext::default();
        for d in validate_str(body, syntax, &ctx) {
            findings.push(Finding {
                subreport: subreport.to_string(),
                formula: label.clone(),
                severity: match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                },
                message: d.message,
                start: d.start,
                end: d.end,
                excerpt: excerpt(body, d.start, d.end),
            });
        }
    };

    for f in &dd.field_definitions {
        if let FieldKindData::Formula(ff) = &f.kind {
            let syntax = match ff.syntax {
                FormulaSyntax::Basic => Syntax::Basic,
                FormulaSyntax::Crystal => Syntax::Crystal,
            };
            check(
                format!("formula \"{}\"", f.name),
                &ff.text.0,
                syntax,
                "formula-field",
            );
        }
    }
    if let Some(sel) = &dd.record_selection {
        check(
            "record-selection formula".into(),
            &sel.0,
            Syntax::Crystal,
            "record-selection",
        );
    }
    if let Some(sel) = &dd.group_selection {
        check(
            "group-selection formula".into(),
            &sel.0,
            Syntax::Crystal,
            "group-selection",
        );
    }
    if let Some(sel) = &dd.saved_data_filter {
        check(
            "saved-data-filter formula".into(),
            &sel.0,
            Syntax::Crystal,
            "saved-data-filter",
        );
    }
    for alert in &dd.alerts {
        let cond_syntax = match alert.condition_syntax {
            FormulaSyntax::Basic => Syntax::Basic,
            FormulaSyntax::Crystal => Syntax::Crystal,
        };
        check(
            format!("alert \"{}\" condition", alert.name),
            &alert.condition.0,
            cond_syntax,
            "alert-condition",
        );
        if let Some(msg) = &alert.message_formula {
            let msg_syntax = match alert.message_syntax {
                FormulaSyntax::Basic => Syntax::Basic,
                FormulaSyntax::Crystal => Syntax::Crystal,
            };
            check(
                format!("alert \"{}\" message", alert.name),
                &msg.0,
                msg_syntax,
                "alert-message",
            );
        }
    }
    for area in &report.report_definition.areas {
        for section in &area.sections {
            for (key, body) in &section.condition_formulas {
                check(
                    format!("section {}'s {key} formula", section.name),
                    body,
                    Syntax::Crystal,
                    "section-format",
                );
            }
        }
    }
    for obj in report.objects() {
        for (key, body) in &obj.format.condition_formulas {
            check(
                format!("{}'s {key} formula", obj.name),
                body,
                Syntax::Crystal,
                "object-format",
            );
        }
        for (key, body) in &obj.border.condition_formulas {
            check(
                format!("{}'s border {key} formula", obj.name),
                body,
                Syntax::Crystal,
                "border-format",
            );
        }
        let font_formulas = match &obj.kind {
            ReportObjectKind::Field(f) => &f.font_color.condition_formulas[..],
            ReportObjectKind::Text(t) => &t.font_color.condition_formulas[..],
            ReportObjectKind::FieldHeading(h) => &h.font_color.condition_formulas[..],
            _ => &[],
        };
        for (key, body) in font_formulas {
            check(
                format!("{}'s font-color {key} formula", obj.name),
                body,
                Syntax::Crystal,
                "font-color-format",
            );
        }
    }

    for sub in &report.subreports {
        let name = if sub.name.is_empty() {
            "subreport"
        } else {
            &sub.name
        };
        let next = if subreport.is_empty() {
            name.to_string()
        } else {
            format!("{subreport}/{name}")
        };
        walk_report(&sub.report, &next, include_source, findings, formulas);
    }
}

/// `eval_formula` — parse, validate, and evaluate an ad-hoc Crystal or Basic syntax formula with
/// optional mock field, parameter, and formula bindings.
pub fn eval_formula(args: &Value) -> Result<Value, ToolError> {
    let formula = req_str(args, "formula")?;
    let syntax = match opt_str(args, "syntax")?
        .unwrap_or("crystal")
        .to_ascii_lowercase()
        .as_str()
    {
        "crystal" => Syntax::Crystal,
        "basic" => Syntax::Basic,
        other => {
            return Err(ToolError::msg(format!(
                "unsupported formula syntax `{other}`; expected `crystal` or `basic`"
            )))
        }
    };

    let (ast, parse_diags) = parse(formula, syntax);
    let validation_diags = validate_str(formula, syntax, &ValidationContext::default());

    let mut ctx = MapContext::default();
    bind_json_map(args.get("fields"), RefKind::Field, &mut ctx)?;
    bind_json_map(args.get("parameters"), RefKind::Parameter, &mut ctx)?;
    bind_json_map(args.get("formulas"), RefKind::Formula, &mut ctx)?;

    let diags_json: Vec<Value> = validation_diags
        .iter()
        .map(|d| {
            json!({
                "severity": match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                },
                "message": d.message,
                "start": d.start,
                "end": d.end,
                "excerpt": excerpt(formula, d.start, d.end),
            })
        })
        .collect();

    if parse_diags.iter().any(|d| d.severity == Severity::Error) {
        return Ok(json!({
            "ok": false,
            "diagnostics": diags_json,
            "error": "formula has syntax errors",
        }));
    }

    match eval(&ast, &ctx) {
        Ok(val) => Ok(json!({
            "ok": true,
            "type": val.type_name(),
            "value": formula_value_to_json(&val),
            "display": val.to_string(),
            "diagnostics": diags_json,
        })),
        Err(err) => Ok(json!({
            "ok": false,
            "error": err.to_string(),
            "diagnostics": diags_json,
        })),
    }
}

fn bind_json_map(
    raw: Option<&Value>,
    kind: RefKind,
    ctx: &mut MapContext,
) -> Result<(), ToolError> {
    let Some(val) = raw else {
        return Ok(());
    };
    if val.is_null() {
        return Ok(());
    }
    let Some(obj) = val.as_object() else {
        return Err(ToolError::msg("binding map must be a JSON object"));
    };
    for (k, v) in obj {
        let trimmed = k
            .trim()
            .trim_matches(['{', '}'])
            .trim_start_matches(['?', '@', '#', '%']);
        let fval = json_to_formula_value(v);
        *ctx = std::mem::take(ctx).with_field(kind, trimmed, fval);
    }
    Ok(())
}

/// Convert a JSON value into a [`rpt_formula::Value`] for formula evaluation and render params.
pub fn json_to_formula_value(v: &Value) -> FormulaValue {
    match v {
        Value::Null => FormulaValue::Null,
        Value::Bool(b) => FormulaValue::Bool(*b),
        Value::Number(n) => FormulaValue::Number(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => {
            if s.starts_with('#') && s.ends_with('#') && s.len() >= 3 {
                if let Ok(dt) = rpt_formula::parse_date_literal(s) {
                    return dt;
                }
            }
            FormulaValue::Str(s.clone())
        }
        Value::Array(items) => {
            FormulaValue::Array(items.iter().map(json_to_formula_value).collect())
        }
        Value::Object(_) => FormulaValue::Str(v.to_string()),
    }
}

fn formula_value_to_json(v: &FormulaValue) -> Value {
    match v {
        FormulaValue::Null => Value::Null,
        FormulaValue::Bool(b) => json!(*b),
        FormulaValue::Number(n) | FormulaValue::Currency(n) => json!(*n),
        FormulaValue::Str(s) => json!(s),
        FormulaValue::Array(items) => {
            Value::Array(items.iter().map(formula_value_to_json).collect())
        }
        other => json!(other.to_string()),
    }
}

fn excerpt(src: &str, start: usize, end: usize) -> String {
    const MAX: usize = 40;
    let end = end.min(src.len());
    if start >= end || !src.is_char_boundary(start) || !src.is_char_boundary(end) {
        return String::new();
    }
    let text = src[start..end].trim();
    match text.char_indices().nth(MAX) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_string(),
    }
}

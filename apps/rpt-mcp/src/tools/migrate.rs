//! Single-call structured migration dossier (`get_migration_brief`) for migrating a `.rpt` or
//! `.rpt.kdl` report into modern target stacks (HTML/CSS→PDF, Typst, QuestPDF, BI, SQL/code).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rpt_formula::{
    is_builtin, parse, validate, Node, NodeKind, Severity, Syntax, ValidationContext, VarScope,
};
use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::model::{
    crosstab_measures, FormulaSyntax, FormulaVariableScope, Report, ReportObjectKind,
    SpecialFieldType,
};
use serde_json::{json, Value};

use crate::cache::{ReportCache, ToolError};
use crate::tools::{opt_str, req_str};

fn parse_dialect(raw: Option<&str>) -> Result<(Dialect, &'static str), ToolError> {
    match raw.unwrap_or("postgres").to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" | "pg" => Ok((Dialect::Postgres, "postgres")),
        "sqlite" => Ok((Dialect::Sqlite, "sqlite")),
        "mysql" | "mariadb" => Ok((Dialect::Mysql, "mysql")),
        "mssql" | "sqlserver" | "tsql" => Ok((Dialect::MsSql, "mssql")),
        "odbc" | "ansi" => Ok((Dialect::Odbc, "odbc")),
        "db2" | "ibmdb2" | "db2i" | "as400" => Ok((Dialect::Db2, "db2")),
        "oracle" | "ora" | "plsql" => Ok((Dialect::Oracle, "oracle")),
        other => Err(ToolError::msg(format!(
            "unsupported SQL dialect `{other}`; expected postgres, mssql, db2, oracle, sqlite, mysql, or odbc"
        ))),
    }
}

fn object_kind_name(kind: &ReportObjectKind) -> &'static str {
    match kind {
        ReportObjectKind::Field(_) => "FieldObject",
        ReportObjectKind::Text(_) => "TextObject",
        ReportObjectKind::FieldHeading(_) => "FieldHeadingObject",
        ReportObjectKind::Line(_) => "LineObject",
        ReportObjectKind::Box(_) => "BoxObject",
        ReportObjectKind::Picture(_) => "PictureObject",
        ReportObjectKind::Subreport(_) => "SubreportObject",
        ReportObjectKind::BlobField(_) => "BlobFieldObject",
        ReportObjectKind::Chart(_) => "ChartObject",
        ReportObjectKind::CrossTab(_) => "CrossTabObject",
        ReportObjectKind::OlapGrid => "OlapGridObject",
        ReportObjectKind::Map(_) => "MapObject",
        ReportObjectKind::Flash => "FlashObject",
        ReportObjectKind::Deferred(_) => "DeferredObject",
        ReportObjectKind::Unknown => "UnknownObject",
    }
}

/// Walk a parsed formula AST to detect likely UFL/unknown function calls and Crystal pass-timing
/// directives (`BeforeReadingRecords`, `WhileReadingRecords`, `WhilePrintingRecords`,
/// `EvaluateAfter`, and `Shared` variables).
fn scan_formula_ast(
    ast: &Node,
    custom_fns: &HashSet<String>,
    unknown_calls: &mut BTreeSet<String>,
    pass_timing: &mut BTreeSet<String>,
) {
    let mut declared_vars = HashSet::new();
    collect_declared_vars(ast, &mut declared_vars);
    walk_ast(ast, custom_fns, &declared_vars, unknown_calls, pass_timing);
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
    unknown_calls: &mut BTreeSet<String>,
    pass_timing: &mut BTreeSet<String>,
) {
    match &node.kind {
        NodeKind::Ident(name) => check_pass_directive(name, pass_timing),
        NodeKind::Call { name, args } => {
            check_pass_directive(name, pass_timing);
            let lower = name.to_ascii_lowercase();
            if !is_builtin(name) && !custom_fns.contains(&lower) && !declared_vars.contains(&lower)
            {
                unknown_calls.insert(name.clone());
            }
            for a in args {
                walk_ast(a, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
        }
        NodeKind::Declare {
            scope, names, init, ..
        } => {
            if *scope == VarScope::Shared {
                for n in names {
                    pass_timing.insert(format!("Shared variable `{n}`"));
                }
            }
            if let Some(e) = init {
                walk_ast(e, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
        }
        NodeKind::Array(items) | NodeKind::Seq(items) | NodeKind::Unparsed(items) => {
            for item in items {
                walk_ast(item, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
        }
        NodeKind::Index { base, index } => {
            walk_ast(base, custom_fns, declared_vars, unknown_calls, pass_timing);
            walk_ast(index, custom_fns, declared_vars, unknown_calls, pass_timing);
        }
        NodeKind::Unary { expr, .. } | NodeKind::Assign { value: expr, .. } => {
            walk_ast(expr, custom_fns, declared_vars, unknown_calls, pass_timing);
        }
        NodeKind::Binary { left, right, .. } => {
            walk_ast(left, custom_fns, declared_vars, unknown_calls, pass_timing);
            walk_ast(right, custom_fns, declared_vars, unknown_calls, pass_timing);
        }
        NodeKind::If {
            cond,
            then,
            elifs,
            els,
        } => {
            walk_ast(cond, custom_fns, declared_vars, unknown_calls, pass_timing);
            walk_ast(then, custom_fns, declared_vars, unknown_calls, pass_timing);
            for (c, b) in elifs {
                walk_ast(c, custom_fns, declared_vars, unknown_calls, pass_timing);
                walk_ast(b, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
            if let Some(e) = els {
                walk_ast(e, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
        }
        NodeKind::While { cond, body, .. } => {
            walk_ast(cond, custom_fns, declared_vars, unknown_calls, pass_timing);
            walk_ast(body, custom_fns, declared_vars, unknown_calls, pass_timing);
        }
        NodeKind::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            walk_ast(from, custom_fns, declared_vars, unknown_calls, pass_timing);
            walk_ast(to, custom_fns, declared_vars, unknown_calls, pass_timing);
            if let Some(s) = step {
                walk_ast(s, custom_fns, declared_vars, unknown_calls, pass_timing);
            }
            walk_ast(body, custom_fns, declared_vars, unknown_calls, pass_timing);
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

/// Build a recursive migration brief for one report scope (main report or subreport).
fn brief_for_scope(r: &Report, name: &str, dialect: Dialect, dialect_label: &str) -> Value {
    let dd = &r.data_definition;
    let po = &r.print_options;
    let si = &r.summary_info;

    // ── Data sources & SQL ───────────────────────────────────────────────────────────────
    let tables: Vec<Value> = r
        .database
        .tables
        .iter()
        .map(|t| {
            let conn_attrs: BTreeMap<&str, &str> = t
                .connection
                .attributes
                .iter()
                .filter(|(k, _)| {
                    let kl = k.to_ascii_lowercase();
                    !kl.contains("password") && !kl.contains("pwd") && !kl.contains("secret")
                })
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            json!({
                "name": t.name,
                "alias": t.alias,
                "qualifiedName": t.qualified_name,
                "columnCount": t.data_fields.len(),
                "columns": t.data_fields.iter().map(|c| json!({
                    "name": c.name,
                    "valueType": format!("{:?}", c.value_type),
                })).collect::<Vec<_>>(),
                "commandText": t.command_text,
                "commandParameters": t.parameters.iter().map(|p| json!({
                    "name": p.name,
                    "valueType": format!("{:?}", p.value_type),
                })).collect::<Vec<_>>(),
                "connectionKind": format!("{:?}", t.connection.kind),
                "connectionAttributes": conn_attrs,
            })
        })
        .collect();

    let links: Vec<Value> = r
        .database
        .links
        .iter()
        .map(|l| {
            json!({
                "sourceTable": l.source_table_alias,
                "targetTable": l.target_table_alias,
                "joinKind": format!("{:?}", l.join_kind),
                "operator": format!("{:?}", l.operator),
                "sourceFields": l.source_fields,
                "targetFields": l.target_fields,
            })
        })
        .collect();

    let sql_exprs: Vec<(String, String)> = dd
        .sql_expression_fields()
        .map(|(fd, x)| (fd.name.clone(), x.text.clone()))
        .collect();
    let selection = dd.record_selection.as_ref().map(|f| f.0.as_str());
    let built_query = build_query_for_report(r, &sql_exprs, selection, &[], dialect).ok();
    let non_pushed_selection: Vec<String> = built_query
        .as_ref()
        .map(|q| q.not_pushed.clone())
        .unwrap_or_default();
    let generated_sql = built_query.map(|q| {
        json!({
            "dialect": dialect_label,
            "sql": q.sql,
            "notPushedToWhere": q.not_pushed,
        })
    });

    let sql_expressions: Vec<Value> = dd
        .sql_expression_fields()
        .map(|(fd, x)| {
            json!({
                "name": fd.name,
                "valueType": format!("{:?}", fd.value_type),
                "sql": x.text,
            })
        })
        .collect();

    // ── Parameters ───────────────────────────────────────────────────────────────────────
    let parameters: Vec<Value> = dd
        .parameter_fields()
        .map(|(fd, p)| {
            json!({
                "name": fd.name,
                "valueKind": format!("{:?}", p.value_kind),
                "discreteOrRange": format!("{:?}", p.discrete_or_range_kind),
                "promptText": p.prompt_text,
                "allowMultiple": p.allow_multiple_values,
                "allowNull": p.allow_null_value,
                "optional": p.optional_prompt,
                "defaultValues": p.default_values.iter().map(|v| &v.value).collect::<Vec<_>>(),
                "dynamicLov": p.dynamic_lov.as_ref().map(|lov| json!({
                    "sourceKind": format!("{:?}", lov.source_kind),
                    "source": lov.source,
                    "valueField": lov.value_field,
                    "descriptionField": lov.description_field,
                })),
            })
        })
        .collect();

    // ── Formulas (with static validation + UFL / pass-timing risk scanning) ──────────────
    let mut scanner = FormulaScanner::new(&dd.custom_functions, &dd.formula_variables);

    if let Some(sel) = &dd.record_selection {
        scanner.check_and_scan("recordSelection", &sel.0, Syntax::Crystal);
    }
    if let Some(gsel) = &dd.group_selection {
        scanner.check_and_scan("groupSelection", &gsel.0, Syntax::Crystal);
    }

    let formulas: Vec<Value> = dd
        .formula_fields()
        .map(|(fd, ff)| {
            let syntax = match ff.syntax {
                FormulaSyntax::Crystal => Syntax::Crystal,
                FormulaSyntax::Basic => Syntax::Basic,
            };
            let (error_count, warning_count) = scanner.check_and_scan(&fd.name, &ff.text.0, syntax);
            json!({
                "name": fd.name,
                "valueType": format!("{:?}", fd.value_type),
                "syntax": format!("{:?}", ff.syntax),
                "nullTreatment": format!("{:?}", ff.null_treatment),
                "body": ff.text.0,
                "validationErrors": error_count,
                "validationWarnings": warning_count,
            })
        })
        .collect();

    let custom_functions: Vec<Value> = dd
        .custom_functions
        .iter()
        .map(|c| {
            let syntax = match c.syntax {
                FormulaSyntax::Crystal => Syntax::Crystal,
                FormulaSyntax::Basic => Syntax::Basic,
            };
            scanner.scan_custom_function(&c.name, &c.text, syntax);
            json!({
                "name": c.name,
                "syntax": format!("{:?}", c.syntax),
                "body": c.text,
            })
        })
        .collect();

    let summaries: Vec<Value> = dd
        .summary_fields()
        .map(|(fd, sf)| {
            json!({
                "name": fd.name,
                "operation": format!("{:?}", sf.operation),
                "field": sf.summarized_field,
                "secondaryField": (!sf.secondary_summarized_field.is_empty()).then_some(&sf.secondary_summarized_field),
                "groupIndex": sf.group_index,
                "isPercentage": sf.is_percentage_summary,
            })
        })
        .collect();

    let running_totals: Vec<Value> = dd
        .running_total_fields()
        .map(|(fd, rt)| {
            json!({
                "name": fd.name,
                "operation": format!("{:?}", rt.operation),
                "field": rt.summarized_field,
                "evaluate": format!("{:?}", rt.evaluation),
                "reset": format!("{:?}", rt.reset),
                "onChangeField": (!rt.on_change_field.is_empty()).then_some(&rt.on_change_field),
            })
        })
        .collect();

    let mut pagination_and_underlay_flags: BTreeSet<String> = BTreeSet::new();
    if po.multi_column.is_some() {
        pagination_and_underlay_flags.insert("MultiColumn detail layout".to_string());
    }
    for (_, sp) in dd.special_fields() {
        if matches!(
            sp.special_type,
            SpecialFieldType::PageNofM | SpecialFieldType::TotalPageCount
        ) {
            pagination_and_underlay_flags.insert(format!("SpecialField::{:?}", sp.special_type));
        }
    }

    let groups: Vec<Value> = dd
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            if g.area_format.keep_group_together {
                pagination_and_underlay_flags.insert(format!("Group {} KeepGroupTogether", i + 1));
            }
            if g.area_format.repeat_group_header {
                pagination_and_underlay_flags.insert(format!("Group {} RepeatGroupHeader", i + 1));
            }
            json!({
                "level": i + 1,
                "conditionField": g.condition_field,
                "direction": format!("{:?}", g.sort.direction),
                "sortField": g.sort.field,
                "dateCondition": g.date_condition.as_ref().map(|c| c.token()),
                "keepTogether": g.area_format.keep_group_together,
                "repeatHeader": g.area_format.repeat_group_header,
                "topN": g.sort.topn.as_ref().map(|t| json!({
                    "numberOfGroups": t.number_of_groups,
                    "discardOthers": t.discard_others,
                    "othersName": t.not_in_topn_name,
                    "withTies": t.with_ties,
                })),
                "specifiedOrderValues": g.hierarchical.len(),
                "hierarchicalOptions": g.hierarchical_options.as_ref().map(|h| json!({
                    "enabled": h.enabled,
                    "parentIdField": h.parent_id_field,
                    "instanceIdField": h.instance_id_field,
                    "groupIndentTwips": h.group_indent.0,
                })),
            })
        })
        .collect();

    let record_sorts: Vec<Value> = dd
        .record_sorts
        .iter()
        .map(|s| {
            json!({
                "field": s.field,
                "direction": format!("{:?}", s.direction),
            })
        })
        .collect();

    // ── Layout, conditional-formula bodies, maps, dynamic pictures & risks ───────────────
    let mut object_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut charts = Vec::new();
    let mut crosstabs = Vec::new();
    let mut maps = Vec::new();
    let mut dynamic_pictures = Vec::new();
    let mut subreport_objects = Vec::new();
    let mut conditional_formulas = Vec::new();
    let mut embedded_picture_count = 0usize;
    let mut sections = Vec::new();
    let mut unsupported_or_rare_objects: BTreeSet<String> = BTreeSet::new();

    if !dd.alerts.is_empty() {
        unsupported_or_rare_objects.insert(format!("ReportAlerts ({})", dd.alerts.len()));
    }

    for area in &r.report_definition.areas {
        for (prop, body) in &area.condition_formulas {
            push_conditional(
                &mut scanner,
                &mut conditional_formulas,
                "area",
                &area.name,
                prop,
                body,
            );
        }
        for sec in &area.sections {
            for (prop, body) in &sec.condition_formulas {
                push_conditional(
                    &mut scanner,
                    &mut conditional_formulas,
                    "section",
                    &sec.name,
                    prop,
                    body,
                );
            }
            if sec.format.underlay_section {
                pagination_and_underlay_flags
                    .insert(format!("Section `{}` UnderlayFollowing", sec.name));
            }
            if sec.format.base.reset_page_number_after {
                pagination_and_underlay_flags
                    .insert(format!("Section `{}` ResetPageNumberAfter", sec.name));
            }
            if sec.format.base.print_at_bottom_of_page {
                pagination_and_underlay_flags
                    .insert(format!("Section `{}` PrintAtBottomOfPage", sec.name));
            }
            sections.push(json!({
                "area": area.name,
                "kind": format!("{:?}", area.kind),
                "name": sec.name,
                "heightTwips": sec.height.0,
                "suppress": sec.format.base.suppress,
                "suppressIfBlank": sec.format.suppress_if_blank,
                "underlayFollowing": sec.format.underlay_section,
                "keepTogether": sec.format.base.keep_together,
                "newPageBefore": sec.format.base.new_page_before,
                "newPageAfter": sec.format.base.new_page_after,
                "resetPageNumberAfter": sec.format.base.reset_page_number_after,
                "printAtBottomOfPage": sec.format.base.print_at_bottom_of_page,
                "objectCount": sec.objects.len(),
            }));
            for obj in &sec.objects {
                *object_counts
                    .entry(object_kind_name(&obj.kind))
                    .or_default() += 1;
                for (prop, body) in &obj.format.condition_formulas {
                    push_conditional(
                        &mut scanner,
                        &mut conditional_formulas,
                        "object",
                        &obj.name,
                        prop,
                        body,
                    );
                }
                for (prop, body) in &obj.border.condition_formulas {
                    push_conditional(
                        &mut scanner,
                        &mut conditional_formulas,
                        "border",
                        &obj.name,
                        prop,
                        body,
                    );
                }
                if let Some(f) = &obj.format.suppress.formula {
                    push_conditional(
                        &mut scanner,
                        &mut conditional_formulas,
                        "object-suppress",
                        &obj.name,
                        "Suppress",
                        &f.0,
                    );
                }
                match &obj.kind {
                    ReportObjectKind::Field(f) => {
                        for (prop, body) in &f.font_color.condition_formulas {
                            push_conditional(
                                &mut scanner,
                                &mut conditional_formulas,
                                "font-color",
                                &obj.name,
                                prop,
                                body,
                            );
                        }
                    }
                    ReportObjectKind::Text(t) => {
                        for (prop, body) in &t.font_color.condition_formulas {
                            push_conditional(
                                &mut scanner,
                                &mut conditional_formulas,
                                "font-color",
                                &obj.name,
                                prop,
                                body,
                            );
                        }
                    }
                    ReportObjectKind::Picture(p) => {
                        if !p.data.is_empty() {
                            embedded_picture_count += 1;
                        }
                        if let Some(loc) = &p.location_formula {
                            if !loc.0.trim().is_empty() {
                                scanner.check_and_scan(
                                    &format!("picture:{}.locationFormula", obj.name),
                                    &loc.0,
                                    Syntax::Crystal,
                                );
                                dynamic_pictures.push(json!({
                                    "name": obj.name,
                                    "section": sec.name,
                                    "locationFormula": loc.0,
                                    "hasEmbeddedFallback": !p.data.is_empty(),
                                }));
                            }
                        } else if let Some((_, body)) =
                            obj.format.condition_formulas.iter().find(|(k, b)| {
                                k.eq_ignore_ascii_case("Graphic_Location") && !b.trim().is_empty()
                            })
                        {
                            dynamic_pictures.push(json!({
                                "name": obj.name,
                                "section": sec.name,
                                "locationFormula": body,
                                "hasEmbeddedFallback": !p.data.is_empty(),
                            }));
                        }
                    }
                    ReportObjectKind::Chart(c) => {
                        let data_refs = if !c.data_refs.is_empty() {
                            &c.data_refs
                        } else {
                            &c.definition.data_refs
                        };
                        let category_refs = if !c.category_refs.is_empty() {
                            &c.category_refs
                        } else {
                            &c.definition.category_refs
                        };
                        charts.push(json!({
                            "name": obj.name,
                            "section": sec.name,
                            "graphType": format!("{:?}", c.definition.graph_type),
                            "layoutType": format!("{:?}", c.definition.layout_type),
                            "title": c.definition.title,
                            "dataRefs": data_refs,
                            "categoryRefs": category_refs,
                        }));
                    }
                    ReportObjectKind::CrossTab(ct) => {
                        let measures: Vec<Value> = crosstab_measures(r)
                            .into_iter()
                            .map(|m| {
                                json!({
                                    "operation": format!("{:?}", m.operation),
                                    "field": m.field,
                                    "isPercentage": m.is_percentage,
                                })
                            })
                            .collect();
                        crosstabs.push(json!({
                            "name": obj.name,
                            "section": sec.name,
                            "rows": ct.rows.iter().filter(|d| !d.field_ref.is_empty()).map(|d| json!({
                                "field": d.field_ref,
                                "period": d.period.as_ref().map(|p| p.token()),
                            })).collect::<Vec<_>>(),
                            "columns": ct.columns.iter().filter(|d| !d.field_ref.is_empty()).map(|d| json!({
                                "field": d.field_ref,
                                "period": d.period.as_ref().map(|p| p.token()),
                            })).collect::<Vec<_>>(),
                            "measures": measures,
                        }));
                    }
                    ReportObjectKind::Map(m) => {
                        maps.push(json!({
                            "name": obj.name,
                            "section": sec.name,
                            "title": m.title,
                            "geographicField": m.geographic_field,
                            "layoutType": format!("{:?}", m.layout_type),
                            "dataRefs": m.data_refs,
                            "categoryRefs": m.category_refs,
                        }));
                    }
                    ReportObjectKind::Subreport(sr) => {
                        subreport_objects.push(json!({
                            "name": obj.name,
                            "section": sec.name,
                            "target": sr.subreport_name,
                            "onDemand": sr.on_demand,
                            "links": sr.links.iter().map(|l| json!({
                                "main": l.main_report_field,
                                "sub": l.subreport_field,
                                "parameter": l.linked_parameter,
                            })).collect::<Vec<_>>(),
                        }));
                    }
                    ReportObjectKind::OlapGrid => {
                        unsupported_or_rare_objects
                            .insert(format!("OlapGridObject `{}`", obj.name));
                    }
                    ReportObjectKind::Flash => {
                        unsupported_or_rare_objects.insert(format!("FlashObject `{}`", obj.name));
                    }
                    ReportObjectKind::Deferred(code) => {
                        unsupported_or_rare_objects
                            .insert(format!("DeferredObject(0x{code:04x}) `{}`", obj.name));
                    }
                    ReportObjectKind::Unknown => {
                        unsupported_or_rare_objects.insert(format!("UnknownObject `{}`", obj.name));
                    }
                    _ => {}
                }
            }
        }
    }

    let dynamic_image_names: Vec<String> = dynamic_pictures
        .iter()
        .filter_map(|p| p["name"].as_str().map(str::to_string))
        .collect();
    let has_risks = !non_pushed_selection.is_empty()
        || !scanner.formula_errors.is_empty()
        || !scanner.unknown_or_ufl_functions.is_empty()
        || !scanner.pass_timing_deps.is_empty()
        || !pagination_and_underlay_flags.is_empty()
        || !dynamic_image_names.is_empty()
        || !unsupported_or_rare_objects.is_empty();

    let subreports: Vec<Value> = r
        .subreports
        .iter()
        .map(|s| brief_for_scope(&s.report, &s.name, dialect, dialect_label))
        .collect();

    json!({
        "name": name,
        "summaryInfo": {
            "title": si.title,
            "subject": si.subject,
            "author": si.author,
            "comments": si.comments,
        },
        "page": {
            "paperSize": format!("{:?}", po.paper_size),
            "orientation": format!("{:?}", po.paper_orientation),
            "contentWidthTwips": po.content_width.0,
            "contentHeightTwips": po.content_height.0,
            "marginsTwips": {
                "left": po.margins.left.0,
                "right": po.margins.right.0,
                "top": po.margins.top.0,
                "bottom": po.margins.bottom.0,
            },
        },
        "hasSavedData": r.has_saved_data,
        "savedDataRows": r.saved_data.as_ref().map(|s| s.rows.len()),
        "dataSources": {
            "tables": tables,
            "links": links,
            "generatedSql": generated_sql,
            "sqlExpressions": sql_expressions,
        },
        "parameters": parameters,
        "businessLogic": {
            "recordSelection": dd.record_selection.as_ref().map(|f| &f.0),
            "groupSelection": dd.group_selection.as_ref().map(|f| &f.0),
            "savedDataFilter": dd.saved_data_filter.as_ref().map(|f| &f.0),
            "formulas": formulas,
            "conditionalFormulas": conditional_formulas,
            "summaries": summaries,
            "runningTotals": running_totals,
            "groups": groups,
            "recordSorts": record_sorts,
            "customFunctions": custom_functions,
            "alerts": dd.alerts.iter().map(|a| json!({
                "name": a.name,
                "condition": a.condition.0,
                "messageFormula": a.message_formula.as_ref().map(|f| &f.0),
            })).collect::<Vec<_>>(),
        },
        "layoutInventory": {
            "sections": sections,
            "objectCountsByKind": object_counts,
            "charts": charts,
            "crossTabs": crosstabs,
            "maps": maps,
            "dynamicPictures": dynamic_pictures,
            "subreportObjects": subreport_objects,
            "conditionalFormulaCount": conditional_formulas.len(),
            "embeddedPictureCount": embedded_picture_count,
        },
        "migrationRisks": {
            "hasRisks": has_risks,
            "nonPushedSelection": non_pushed_selection,
            "formulaErrors": scanner.formula_errors,
            "unknownOrUflFunctions": scanner.unknown_or_ufl_functions.into_iter().collect::<Vec<_>>(),
            "passTimingDependencies": scanner.pass_timing_deps.into_iter().collect::<Vec<_>>(),
            "paginationAndUnderlayFlags": pagination_and_underlay_flags.into_iter().collect::<Vec<_>>(),
            "dynamicImageFormulas": dynamic_image_names,
            "unsupportedOrRareObjects": unsupported_or_rare_objects.into_iter().collect::<Vec<_>>(),
        },
        "subreports": subreports,
    })
}

/// Stateful helper that validates formulas and collects UFL / pass-timing risks without
/// overlapping closure borrows.
struct FormulaScanner {
    custom_fn_names: HashSet<String>,
    val_ctx: ValidationContext,
    unknown_or_ufl_functions: BTreeSet<String>,
    pass_timing_deps: BTreeSet<String>,
    formula_errors: Vec<Value>,
}

impl FormulaScanner {
    fn new(
        custom_functions: &[rpt_reader::model::CustomFunction],
        formula_variables: &[rpt_reader::model::FormulaVariable],
    ) -> Self {
        let custom_fn_names: HashSet<String> = custom_functions
            .iter()
            .map(|c| c.name.to_ascii_lowercase())
            .collect();
        let val_ctx = if custom_fn_names.is_empty() {
            ValidationContext::default()
        } else {
            ValidationContext::default().with_functions(custom_fn_names.iter().cloned())
        };
        let mut pass_timing_deps = BTreeSet::new();
        for fv in formula_variables {
            if fv.scope == FormulaVariableScope::Shared {
                pass_timing_deps.insert(format!("Shared variable `{}`", fv.name));
            }
        }
        Self {
            custom_fn_names,
            val_ctx,
            unknown_or_ufl_functions: BTreeSet::new(),
            pass_timing_deps,
            formula_errors: Vec::new(),
        }
    }

    fn scan_custom_function(&mut self, name: &str, body: &str, syntax: Syntax) {
        if body.trim().is_empty() {
            return;
        }
        let (parsed, parse_diags) = rpt_formula::parse_custom_function(name, body, syntax);
        for d in &parse_diags {
            if d.severity == Severity::Error {
                self.formula_errors.push(json!({
                    "formula": format!("customFunction:{name}"),
                    "message": d.message,
                }));
            }
        }
        if let Some(def) = parsed {
            for p in &def.params {
                if let Some(default) = &p.default {
                    scan_formula_ast(
                        default,
                        &self.custom_fn_names,
                        &mut self.unknown_or_ufl_functions,
                        &mut self.pass_timing_deps,
                    );
                }
            }
            scan_formula_ast(
                &def.body,
                &self.custom_fn_names,
                &mut self.unknown_or_ufl_functions,
                &mut self.pass_timing_deps,
            );
        }
    }

    fn check_and_scan(&mut self, label: &str, body: &str, syntax: Syntax) -> (usize, usize) {
        if body.trim().is_empty() {
            return (0, 0);
        }
        let (ast, mut diags) = parse(body, syntax);
        scan_formula_ast(
            &ast,
            &self.custom_fn_names,
            &mut self.unknown_or_ufl_functions,
            &mut self.pass_timing_deps,
        );
        diags.extend(validate(&ast, &self.val_ctx));
        let mut errs = 0usize;
        for d in &diags {
            if d.severity == Severity::Error {
                errs += 1;
                self.formula_errors.push(json!({
                    "formula": label,
                    "message": d.message,
                }));
            }
        }
        (errs, diags.len() - errs)
    }
}

fn push_conditional(
    scanner: &mut FormulaScanner,
    out: &mut Vec<Value>,
    scope: &'static str,
    owner: &str,
    property: &str,
    body: &str,
) {
    if body.trim().is_empty() {
        return;
    }
    let label = format!("{scope}:{owner}.{property}");
    scanner.check_and_scan(&label, body, Syntax::Crystal);
    out.push(json!({
        "scope": scope,
        "owner": owner,
        "property": property,
        "body": body,
    }));
}

/// `get_migration_brief` — single-call structured migration specification for a `.rpt` or
/// `.rpt.kdl` report (and all nested subreports).
pub fn get_migration_brief(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let (dialect, dialect_label) = parse_dialect(opt_str(args, "dialect")?)?;
    let cached = cache.load(path_arg)?;
    let report_name = cached
        .path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| cached.path.display().to_string());

    let decode_coverage = cached.rpt().map(|rpt| {
        let cov = rpt.decode_coverage();
        let unknown: usize = cov.streams.iter().map(|s| s.unknown_records).sum();
        let total: usize = cov.streams.iter().map(|s| s.tree_records).sum();
        json!({
            "streams": cov.streams.len(),
            "totalRecords": total,
            "unknownRecords": unknown,
            "warning": cov.warning(),
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "sourceFormat": if cached.is_kdl() { "kdl" } else { "rpt" },
        "decodeCoverage": decode_coverage,
        "report": brief_for_scope(cached.report(), &report_name, dialect, dialect_label),
    }))
}

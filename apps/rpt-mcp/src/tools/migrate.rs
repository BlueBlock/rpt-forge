//! Single-call structured migration dossier (`get_migration_brief`) for migrating a `.rpt` or
//! `.rpt.kdl` report into modern target stacks (HTML/CSS→PDF, Typst, QuestPDF, BI, SQL/code).

use std::collections::BTreeMap;

use rpt_formula::{validate_str, Severity, Syntax, ValidationContext};
use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::model::{crosstab_measures, FormulaSyntax, Report, ReportObjectKind};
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
    let generated_sql = build_query_for_report(r, &sql_exprs, selection, &[], dialect)
        .ok()
        .map(|q| {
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

    // ── Formulas (with static validation status) ─────────────────────────────────────────
    let val_ctx = ValidationContext::default();

    let formulas: Vec<Value> = dd
        .formula_fields()
        .map(|(fd, ff)| {
            let syntax = match ff.syntax {
                FormulaSyntax::Crystal => Syntax::Crystal,
                FormulaSyntax::Basic => Syntax::Basic,
            };
            let diags = if ff.text.0.trim().is_empty() {
                Vec::new()
            } else {
                validate_str(&ff.text.0, syntax, &val_ctx)
            };
            let error_count = diags
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .count();
            json!({
                "name": fd.name,
                "valueType": format!("{:?}", fd.value_type),
                "syntax": format!("{:?}", ff.syntax),
                "nullTreatment": format!("{:?}", ff.null_treatment),
                "body": ff.text.0,
                "validationErrors": error_count,
                "validationWarnings": diags.len() - error_count,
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

    let groups: Vec<Value> = dd
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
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

    // ── Layout & visual inventory ────────────────────────────────────────────────────────
    let mut object_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut charts = Vec::new();
    let mut crosstabs = Vec::new();
    let mut subreport_objects = Vec::new();
    let mut conditional_formula_count = 0usize;
    let mut embedded_picture_count = 0usize;
    let mut sections = Vec::new();

    for area in &r.report_definition.areas {
        conditional_formula_count += area.condition_formulas.len();
        for sec in &area.sections {
            conditional_formula_count += sec.condition_formulas.len();
            sections.push(json!({
                "area": area.name,
                "kind": format!("{:?}", area.kind),
                "name": sec.name,
                "heightTwips": sec.height.0,
                "suppress": sec.format.base.suppress,
                "suppressIfBlank": sec.format.suppress_if_blank,
                "keepTogether": sec.format.base.keep_together,
                "newPageBefore": sec.format.base.new_page_before,
                "newPageAfter": sec.format.base.new_page_after,
                "objectCount": sec.objects.len(),
            }));
            for obj in &sec.objects {
                *object_counts
                    .entry(object_kind_name(&obj.kind))
                    .or_default() += 1;
                conditional_formula_count += obj.format.condition_formulas.len();
                conditional_formula_count += obj.border.condition_formulas.len();
                if obj.format.suppress.formula.is_some() {
                    conditional_formula_count += 1;
                }
                match &obj.kind {
                    ReportObjectKind::Picture(p) => {
                        if !p.data.is_empty() {
                            embedded_picture_count += 1;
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
                    _ => {}
                }
            }
        }
    }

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
            "summaries": summaries,
            "runningTotals": running_totals,
            "groups": groups,
            "recordSorts": record_sorts,
            "customFunctions": dd.custom_functions.iter().map(|c| &c.name).collect::<Vec<_>>(),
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
            "subreportObjects": subreport_objects,
            "conditionalFormulaCount": conditional_formula_count,
            "embeddedPictureCount": embedded_picture_count,
        },
        "subreports": subreports,
    })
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

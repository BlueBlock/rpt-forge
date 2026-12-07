//! Faceted read-only inspection tools over the `rpt-reader` semantic report model.
//!
//! Every tool returns compact, LLM-friendly JSON rather than dumping the entire report model,
//! and walks subreports recursively (no 1-level SDK limit).

use std::collections::BTreeMap;

use rpt_query::{build_query_for_report, Dialect};
use rpt_reader::model::{
    ConnectionInfo, FormulaSyntax, ParameterValue, Report, ReportObject, ReportObjectKind,
    Subreport, Table,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::cache::{CachedReport, ReportCache, ToolError};
use crate::tools::{opt_str, opt_usize, req_str};

/// Recursively project a facet over a main report and every nested subreport.
fn per_report<F>(report: &Report, name: &str, mut project: F) -> Value
where
    F: FnMut(&Report) -> Value,
{
    fn walk<F>(report: &Report, name: &str, project: &mut F) -> Value
    where
        F: FnMut(&Report) -> Value,
    {
        let mut obj = match project(report) {
            Value::Object(map) => map,
            other => {
                let mut m = serde_json::Map::new();
                m.insert("value".into(), other);
                m
            }
        };
        obj.insert("report".into(), Value::String(name.to_string()));
        if !report.subreports.is_empty() {
            let subs: Vec<Value> = report
                .subreports
                .iter()
                .map(|s| {
                    let sub_name = if s.name.is_empty() {
                        "(unnamed)"
                    } else {
                        &s.name
                    };
                    walk(&s.report, sub_name, project)
                })
                .collect();
            obj.insert("subreports".into(), Value::Array(subs));
        }
        Value::Object(obj)
    }

    walk(report, name, &mut project)
}

fn report_display_name(cached: &CachedReport) -> String {
    cached
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("report.rpt")
        .to_string()
}

fn syntax_label(s: FormulaSyntax) -> &'static str {
    match s {
        FormulaSyntax::Basic => "basic",
        FormulaSyntax::Crystal => "crystal",
    }
}

fn object_kind_name(kind: &ReportObjectKind) -> &'static str {
    match kind {
        ReportObjectKind::Field(_) => "FieldObject",
        ReportObjectKind::Text(_) => "TextObject",
        ReportObjectKind::FieldHeading(_) => "FieldHeadingObject",
        ReportObjectKind::Box(_) => "BoxObject",
        ReportObjectKind::Line(_) => "LineObject",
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

fn conn_attr<'a>(conn: &'a ConnectionInfo, key: &str) -> Option<&'a str> {
    conn.attributes
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .filter(|s| !s.is_empty())
}

fn is_command_table(t: &Table) -> bool {
    t.command_text
        .as_deref()
        .is_some_and(|c| !c.trim().is_empty())
}

fn summarize_connection(conn: &ConnectionInfo) -> Value {
    let server = conn_attr(conn, "QE_ServerDescription").or_else(|| conn_attr(conn, "Server"));
    let database = conn_attr(conn, "QE_DatabaseName").or_else(|| conn_attr(conn, "Database"));
    let database_type = conn_attr(conn, "QE_DatabaseType");
    let driver = conn_attr(conn, "Database_DLL");
    json!({
        "kind": format!("{:?}", conn.kind),
        "server": server,
        "database": database,
        "databaseType": database_type,
        "driver": driver,
        "user": conn.user_name,
    })
}

fn serialize_param_value(v: &ParameterValue) -> Value {
    if let Some(r) = &v.range {
        json!({
            "kind": "range",
            "begin": v.value,
            "end": r.end_value,
            "lowerBound": format!("{:?}", r.lower_bound),
            "upperBound": format!("{:?}", r.upper_bound),
            "description": v.description,
        })
    } else {
        json!({
            "kind": "discrete",
            "value": v.value,
            "description": v.description,
        })
    }
}

fn count_sections(report: &Report) -> usize {
    report
        .report_definition
        .areas
        .iter()
        .map(|a| a.sections.len())
        .sum()
}

fn collect_subreport_names(report: &Report, prefix: &str, out: &mut Vec<String>) {
    for sub in &report.subreports {
        let label = if prefix.is_empty() {
            sub.name.clone()
        } else {
            format!("{prefix}/{}", sub.name)
        };
        out.push(label.clone());
        collect_subreport_names(&sub.report, &label, out);
    }
}

/// `get_report_summary` — high-level overview of a `.rpt` file.
pub fn get_report_summary(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let report = cached.report();
    let dd = &report.data_definition;
    let po = &report.print_options;
    let si = &report.summary_info;

    let mut subreport_names = Vec::new();
    collect_subreport_names(report, "", &mut subreport_names);

    let command_count = report
        .database
        .tables
        .iter()
        .filter(|t| is_command_table(t))
        .count();

    let decode_coverage = cached.rpt().map(|rpt| {
        let coverage = rpt.decode_coverage();
        let unknown_records: usize = coverage.streams.iter().map(|s| s.unknown_records).sum();
        let total_records: usize = coverage.streams.iter().map(|s| s.tree_records).sum();
        json!({
            "streams": coverage.streams.len(),
            "totalRecords": total_records,
            "unknownRecords": unknown_records,
            "savedDataStatus": format!("{:?}", coverage.saved_data),
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "sourceFormat": if cached.is_kdl() { "kdl" } else { "rpt" },
        "sizeBytes": cached.size_bytes,
        "authoringVersion": report.authoring_version.to_string(),
        "streamVersion": report.version,
        "hasSavedData": report.has_saved_data,
        "savedDataRows": report.saved_data.as_ref().map(|s| s.rows.len()),
        "summaryInfo": {
            "title": si.title,
            "subject": si.subject,
            "author": si.author,
            "comments": si.comments,
            "keywords": si.keywords,
            "revisionNumber": si.revision_number,
            "lastSavedBy": si.last_saved_by,
        },
        "printOptions": {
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
        "counts": {
            "areas": report.report_definition.areas.len(),
            "sections": count_sections(report),
            "objects": report.objects().count(),
            "tables": report.database.tables.len(),
            "commands": command_count,
            "links": report.database.links.len(),
            "parameters": dd.parameter_fields().count(),
            "formulas": dd.formula_fields().count(),
            "sqlExpressions": dd.sql_expression_fields().count(),
            "runningTotals": dd.running_total_fields().count(),
            "summaryFields": dd.summary_fields().count(),
            "groups": dd.groups.len(),
            "recordSorts": dd.record_sorts.len(),
            "customFunctions": dd.custom_functions.len(),
            "alerts": dd.alerts.len(),
            "directSubreports": report.subreports.len(),
            "totalSubreports": subreport_names.len(),
        },
        "subreports": subreport_names,
        "decodeCoverage": decode_coverage,
    }))
}

/// `get_report_structure` — areas and sections with object-kind counts and formatting flags.
pub fn get_report_structure(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);
    let body = per_report(cached.report(), &name, |r| {
        let areas: Vec<Value> = r
            .report_definition
            .areas
            .iter()
            .map(|a| {
                let sections: Vec<Value> = a
                    .sections
                    .iter()
                    .map(|s| {
                        let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
                        for obj in &s.objects {
                            *kinds.entry(object_kind_name(&obj.kind)).or_default() += 1;
                        }
                        let cond_names: Vec<&str> = s
                            .condition_formulas
                            .iter()
                            .map(|(k, _)| k.as_str())
                            .collect();
                        json!({
                            "name": s.name,
                            "kind": format!("{:?}", s.kind),
                            "heightTwips": s.height.0,
                            "suppress": s.format.base.suppress,
                            "suppressIfBlank": s.format.suppress_if_blank,
                            "underlay": s.format.underlay_section,
                            "newPageBefore": s.format.base.new_page_before,
                            "newPageAfter": s.format.base.new_page_after,
                            "keepTogether": s.format.base.keep_together,
                            "objectCount": s.objects.len(),
                            "objectKinds": kinds,
                            "conditionFormulas": cond_names,
                        })
                    })
                    .collect();
                json!({
                    "name": a.name,
                    "kind": format!("{:?}", a.kind),
                    "groupLevel": a.group_level,
                    "suppress": a.format.base.suppress,
                    "hideForDrillDown": a.format.hide_for_drill_down,
                    "sections": sections,
                })
            })
            .collect();
        json!({ "areas": areas })
    });
    Ok(json!({
        "path": cached.path.display().to_string(),
        "structure": body,
    }))
}

fn summarize_object(section_name: &str, obj: &ReportObject) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("section".into(), json!(section_name));
    map.insert("name".into(), json!(obj.name));
    map.insert("kind".into(), json!(object_kind_name(&obj.kind)));
    map.insert(
        "boundsTwips".into(),
        json!({
            "left": obj.bounds.left.0,
            "top": obj.bounds.top.0,
            "width": obj.bounds.width.0,
            "height": obj.bounds.height.0,
        }),
    );
    if obj.format.suppress.value {
        map.insert("suppress".into(), json!(true));
    }
    if let Some(sf) = &obj.format.suppress.formula {
        if !sf.0.trim().is_empty() {
            map.insert("suppressFormula".into(), json!(sf.0));
        }
    }
    if obj.format.can_grow {
        map.insert("canGrow".into(), json!(true));
    }
    if !obj.format.condition_formulas.is_empty() {
        let names: Vec<&str> = obj
            .format
            .condition_formulas
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        map.insert("conditionFormulas".into(), json!(names));
    }

    match &obj.kind {
        ReportObjectKind::Field(f) => {
            map.insert("dataSource".into(), json!(f.data_source));
            map.insert("refKind".into(), json!(format!("{:?}", f.ref_kind)));
            map.insert("valueType".into(), json!(format!("{:?}", f.value_type)));
            if !f.highlights.is_empty() {
                map.insert("highlightRules".into(), json!(f.highlights.len()));
            }
        }
        ReportObjectKind::Text(t) => {
            map.insert("text".into(), json!(t.display));
            if !t.embedded_fields.is_empty() {
                map.insert("embeddedFields".into(), json!(t.embedded_fields));
            }
        }
        ReportObjectKind::FieldHeading(h) => {
            map.insert("text".into(), json!(h.text));
            map.insert("fieldObjectName".into(), json!(h.field_object_name));
        }
        ReportObjectKind::Subreport(s) => {
            map.insert("subreportName".into(), json!(s.subreport_name));
            map.insert("onDemand".into(), json!(s.on_demand));
            map.insert("isImported".into(), json!(s.is_imported));
            map.insert("linkCount".into(), json!(s.links.len()));
        }
        ReportObjectKind::BlobField(b) => {
            map.insert("dataSource".into(), json!(b.data_source));
        }
        ReportObjectKind::Picture(p) => {
            map.insert("pictureType".into(), json!(format!("{:?}", p.picture_type)));
            map.insert(
                "imageFormat".into(),
                json!(format!("{:?}", p.image_format())),
            );
            map.insert("embeddedBytes".into(), json!(p.data.len()));
            if let Some(loc) = &p.location_formula {
                map.insert("locationFormula".into(), json!(loc.0));
            }
        }
        ReportObjectKind::Chart(c) => {
            map.insert(
                "graphType".into(),
                json!(format!("{:?}", c.definition.graph_type)),
            );
            map.insert("dataRefs".into(), json!(c.data_refs));
            map.insert("categoryRefs".into(), json!(c.category_refs));
        }
        ReportObjectKind::CrossTab(ct) => {
            let cols: Vec<&str> = ct
                .columns
                .iter()
                .filter(|d| !d.field_ref.is_empty())
                .map(|d| d.field_ref.as_str())
                .collect();
            let rows: Vec<&str> = ct
                .rows
                .iter()
                .filter(|d| !d.field_ref.is_empty())
                .map(|d| d.field_ref.as_str())
                .collect();
            map.insert("columns".into(), json!(cols));
            map.insert("rows".into(), json!(rows));
            map.insert("fieldRefs".into(), json!(ct.field_refs));
        }
        _ => {}
    }

    Value::Object(map)
}

/// `list_report_objects` — list objects with optional `section` and `kind` filters.
pub fn list_report_objects(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let section_filter = opt_str(args, "section")?;
    let kind_filter = opt_str(args, "kind")?;

    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);
    let body = per_report(cached.report(), &name, |r| {
        let mut objects = Vec::new();
        for area in &r.report_definition.areas {
            for section in &area.sections {
                if let Some(want_sec) = section_filter {
                    if !section.name.eq_ignore_ascii_case(want_sec) {
                        continue;
                    }
                }
                for obj in &section.objects {
                    let kind_str = object_kind_name(&obj.kind);
                    if let Some(want_kind) = kind_filter {
                        if !kind_str.eq_ignore_ascii_case(want_kind) {
                            continue;
                        }
                    }
                    objects.push(summarize_object(&section.name, obj));
                }
            }
        }
        json!({ "objects": objects })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

/// `get_data_sources` — tables, connection metadata (never passwords), and join links.
pub fn get_data_sources(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);
    let body = per_report(cached.report(), &name, |r| {
        let tables: Vec<Value> = r
            .database
            .tables
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "alias": t.alias,
                    "qualifiedName": t.qualified_name,
                    "kind": if is_command_table(t) { "command" } else { "table" },
                    "fieldCount": t.data_fields.len(),
                    "commandParameterCount": t.parameters.len(),
                    "connection": summarize_connection(&t.connection),
                })
            })
            .collect();
        let links: Vec<Value> = r
            .database
            .links
            .iter()
            .map(|l| {
                json!({
                    "joinKind": format!("{:?}", l.join_kind),
                    "operator": format!("{:?}", l.operator),
                    "sourceTable": l.source_table_alias,
                    "targetTable": l.target_table_alias,
                    "sourceFields": l.source_fields,
                    "targetFields": l.target_fields,
                })
            })
            .collect();
        json!({
            "tables": tables,
            "links": links,
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

/// `get_database_fields` — columns of the report's tables, optionally filtered by table name/alias.
pub fn get_database_fields(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let table_filter = opt_str(args, "table")?.map(str::to_lowercase);
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let body = per_report(cached.report(), &name, |r| {
        let tables: Vec<Value> = r
            .database
            .tables
            .iter()
            .filter(|t| match &table_filter {
                Some(want) => t.name.to_lowercase() == *want || t.alias.to_lowercase() == *want,
                None => true,
            })
            .map(|t| {
                let fields: Vec<Value> = t
                    .data_fields
                    .iter()
                    .map(|f| {
                        json!({
                            "name": f.name,
                            "valueType": format!("{:?}", f.value_type),
                            "length": f.length,
                            "shortName": f.short_name,
                            "longName": f.long_name,
                            "description": f.description,
                        })
                    })
                    .collect();
                json!({
                    "name": t.name,
                    "alias": t.alias,
                    "fields": fields,
                })
            })
            .collect();
        json!({ "tables": tables })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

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

/// `get_sql` — generated join SELECT (with WHERE push-down), stored Command SQL, and SQL Expression
/// fields across the main report and all subreports.
pub fn get_sql(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let (dialect, dialect_label) = parse_dialect(opt_str(args, "dialect")?)?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let body = per_report(cached.report(), &name, |r| {
        let sql_exprs: Vec<(String, String)> = r
            .data_definition
            .sql_expression_fields()
            .map(|(fd, x)| (fd.name.clone(), x.text.clone()))
            .collect();
        let selection = r
            .data_definition
            .record_selection
            .as_ref()
            .map(|f| f.0.as_str());

        let generated = build_query_for_report(r, &sql_exprs, selection, &[], dialect)
            .ok()
            .map(|q| {
                let mut tables = Vec::new();
                for c in &q.columns {
                    if !c.alias.is_empty() && !tables.contains(&c.alias) {
                        tables.push(c.alias.clone());
                    }
                }
                json!({
                    "dialect": dialect_label,
                    "sql": q.sql,
                    "tables": tables,
                    "notPushedToWhere": q.not_pushed,
                })
            });

        let commands: Vec<Value> = r
            .database
            .tables
            .iter()
            .filter_map(|t| {
                let sql = t.command_text.as_deref()?;
                if sql.trim().is_empty() {
                    return None;
                }
                let params: Vec<Value> = t
                    .parameters
                    .iter()
                    .map(|p| {
                        json!({
                            "name": p.name,
                            "valueType": format!("{:?}", p.value_type),
                        })
                    })
                    .collect();
                Some(json!({
                    "alias": t.alias,
                    "name": t.name,
                    "sql": sql,
                    "parameters": params,
                }))
            })
            .collect();

        let sql_expressions: Vec<Value> = r
            .data_definition
            .sql_expression_fields()
            .map(|(fd, expr)| {
                json!({
                    "name": fd.name,
                    "valueType": format!("{:?}", fd.value_type),
                    "sql": expr.text,
                })
            })
            .collect();

        json!({
            "generatedQuery": generated,
            "commands": commands,
            "sqlExpressions": sql_expressions,
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

/// `list_parameters` — parameter definitions, types, prompt text, flags, and default/current values.
pub fn list_parameters(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let body = per_report(cached.report(), &name, |r| {
        let params: Vec<Value> = r
            .data_definition
            .parameter_fields()
            .map(|(fd, pf)| {
                json!({
                    "name": fd.name,
                    "parameterType": format!("{:?}", pf.parameter_type),
                    "valueKind": format!("{:?}", pf.value_kind),
                    "promptText": pf.prompt_text,
                    "allowMultipleValues": pf.allow_multiple_values,
                    "allowCustomValues": pf.allow_custom_values,
                    "allowNullValue": pf.allow_null_value,
                    "optionalPrompt": pf.optional_prompt,
                    "showOnPanel": pf.show_on_panel,
                    "promptGroup": pf.prompt_group,
                    "partOfGroup": pf.part_of_group,
                    "defaultValues": pf.default_values.iter().map(serialize_param_value).collect::<Vec<_>>(),
                    "currentValues": pf.current_values.iter().map(serialize_param_value).collect::<Vec<_>>(),
                    "initialValues": pf.initial_values.iter().map(serialize_param_value).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({ "parameters": params })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

/// `list_formulas` — formula fields, SQL expressions, running totals, summary fields, custom
/// functions, and alerts, with an optional case-insensitive `name` substring filter.
pub fn list_formulas(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let needle = opt_str(args, "name")?.map(str::to_lowercase);
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let matches_name = |candidate: &str| match &needle {
        Some(n) => candidate.to_lowercase().contains(n),
        None => true,
    };

    let body = per_report(cached.report(), &name, |r| {
        let dd = &r.data_definition;

        let formulas: Vec<Value> = dd
            .formula_fields()
            .filter(|(fd, _)| matches_name(&fd.name))
            .map(|(fd, ff)| {
                json!({
                    "name": fd.name,
                    "syntax": syntax_label(ff.syntax),
                    "valueType": format!("{:?}", fd.value_type),
                    "nullTreatment": format!("{:?}", ff.null_treatment),
                    "text": ff.text.0,
                })
            })
            .collect();

        let sql_expressions: Vec<Value> = dd
            .sql_expression_fields()
            .filter(|(fd, _)| matches_name(&fd.name))
            .map(|(fd, sf)| {
                json!({
                    "name": fd.name,
                    "valueType": format!("{:?}", fd.value_type),
                    "text": sf.text,
                })
            })
            .collect();

        let running_totals: Vec<Value> = dd
            .running_total_fields()
            .filter(|(fd, _)| matches_name(&fd.name))
            .map(|(fd, rt)| {
                json!({
                    "name": fd.name,
                    "operation": format!("{:?}", rt.operation),
                    "summarizedField": rt.summarized_field,
                    "evaluation": format!("{:?}", rt.evaluation),
                    "reset": format!("{:?}", rt.reset),
                    "onChangeField": if rt.on_change_field.is_empty() { None } else { Some(&rt.on_change_field) },
                })
            })
            .collect();

        let summary_fields: Vec<Value> = dd
            .summary_fields()
            .filter(|(fd, _)| matches_name(&fd.name))
            .map(|(fd, sf)| {
                json!({
                    "name": fd.name,
                    "operation": format!("{:?}", sf.operation),
                    "summarizedField": sf.summarized_field,
                    "isPercentage": sf.is_percentage_summary,
                    "groupIndex": sf.group_index,
                })
            })
            .collect();

        let custom_functions: Vec<Value> = dd
            .custom_functions
            .iter()
            .filter(|cf| matches_name(&cf.name))
            .map(|cf| {
                json!({
                    "name": cf.name,
                    "syntax": syntax_label(cf.syntax),
                    "text": cf.text,
                })
            })
            .collect();

        let alerts: Vec<Value> = dd
            .alerts
            .iter()
            .filter(|a| matches_name(&a.name))
            .map(|a| {
                json!({
                    "name": a.name,
                    "conditionSyntax": syntax_label(a.condition_syntax),
                    "condition": a.condition.0,
                    "messageFormula": a.message_formula.as_ref().map(|m| &m.0),
                })
            })
            .collect();

        json!({
            "formulas": formulas,
            "sqlExpressions": sql_expressions,
            "runningTotals": running_totals,
            "summaryFields": summary_fields,
            "customFunctions": custom_functions,
            "alerts": alerts,
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CondFormulaEntry<'a> {
    owner: String,
    scope: &'static str,
    property: &'a str,
    text: &'a str,
}

fn collect_conditional_formulas(report: &Report) -> Vec<CondFormulaEntry<'_>> {
    let mut out = Vec::new();
    for area in &report.report_definition.areas {
        for section in &area.sections {
            for (k, v) in &section.condition_formulas {
                if !v.trim().is_empty() {
                    out.push(CondFormulaEntry {
                        owner: section.name.clone(),
                        scope: "section",
                        property: k,
                        text: v,
                    });
                }
            }
        }
    }
    for obj in report.objects() {
        for (k, v) in &obj.format.condition_formulas {
            if !v.trim().is_empty() {
                out.push(CondFormulaEntry {
                    owner: obj.name.clone(),
                    scope: "object",
                    property: k,
                    text: v,
                });
            }
        }
        for (k, v) in &obj.border.condition_formulas {
            if !v.trim().is_empty() {
                out.push(CondFormulaEntry {
                    owner: obj.name.clone(),
                    scope: "border",
                    property: k,
                    text: v,
                });
            }
        }
        let font_formulas = match &obj.kind {
            ReportObjectKind::Field(f) => &f.font_color.condition_formulas[..],
            ReportObjectKind::Text(t) => &t.font_color.condition_formulas[..],
            ReportObjectKind::FieldHeading(h) => &h.font_color.condition_formulas[..],
            _ => &[],
        };
        for (k, v) in font_formulas {
            if !v.trim().is_empty() {
                out.push(CondFormulaEntry {
                    owner: obj.name.clone(),
                    scope: "fontColor",
                    property: k,
                    text: v,
                });
            }
        }
    }
    out
}

/// `get_selection_formulas` — record selection, group selection, saved-data filter, and
/// conditional formatting formulas across main + subreports.
pub fn get_selection_formulas(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let body = per_report(cached.report(), &name, |r| {
        let dd = &r.data_definition;
        json!({
            "recordSelection": non_empty_formula(dd.record_selection.as_ref()),
            "groupSelection": non_empty_formula(dd.group_selection.as_ref()),
            "savedDataFilter": non_empty_formula(dd.saved_data_filter.as_ref()),
            "conditionalFormulas": collect_conditional_formulas(r),
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

/// `get_grouping_and_sorting` — group hierarchy and record sort definitions.
pub fn get_grouping_and_sorting(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let name = report_display_name(cached);

    let body = per_report(cached.report(), &name, |r| {
        let dd = &r.data_definition;
        let groups: Vec<Value> = dd
            .groups
            .iter()
            .enumerate()
            .map(|(idx, g)| {
                json!({
                    "level": idx,
                    "conditionField": g.condition_field,
                    "sortField": g.sort.field,
                    "direction": format!("{:?}", g.sort.direction),
                    "dateCondition": g.date_condition.map(|c| c.token()),
                    "topN": g.sort.topn.as_ref().map(|t| json!({
                        "numberOfGroups": t.number_of_groups,
                        "discardOthers": t.discard_others,
                        "othersName": t.not_in_topn_name,
                    })),
                    "hierarchicalOptions": g.hierarchical_options.as_ref().map(|h| json!({
                        "parentIdField": h.parent_id_field,
                        "instanceIdField": h.instance_id_field,
                        "groupIndentTwips": h.group_indent.0,
                    })),
                    "specifiedOrderCount": g.hierarchical.len(),
                })
            })
            .collect();

        let sorts: Vec<Value> = dd
            .record_sorts
            .iter()
            .map(|s| {
                json!({
                    "field": s.field,
                    "direction": format!("{:?}", s.direction),
                    "kind": format!("{:?}", s.kind),
                })
            })
            .collect();

        json!({
            "groups": groups,
            "recordSorts": sorts,
        })
    });

    Ok(json!({
        "path": cached.path.display().to_string(),
        "data": body,
    }))
}

fn summarize_subreport(sub: &Subreport) -> Value {
    let r = &sub.report;
    let links: Vec<Value> = sub
        .links
        .iter()
        .map(|l| {
            json!({
                "mainReportField": l.main_report_field,
                "subreportField": l.subreport_field,
                "linkedParameter": l.linked_parameter,
            })
        })
        .collect();
    let tables: Vec<&str> = r.database.tables.iter().map(|t| t.alias.as_str()).collect();
    let commands: Vec<&str> = r
        .database
        .tables
        .iter()
        .filter(|t| is_command_table(t))
        .map(|t| t.alias.as_str())
        .collect();
    let parameters: Vec<&str> = r
        .data_definition
        .parameter_fields()
        .map(|(fd, _)| fd.name.as_str())
        .collect();
    let formulas: Vec<&str> = r
        .data_definition
        .formula_fields()
        .map(|(fd, _)| fd.name.as_str())
        .collect();
    let nested: Vec<Value> = r.subreports.iter().map(summarize_subreport).collect();

    json!({
        "name": sub.name,
        "links": links,
        "tables": tables,
        "commands": commands,
        "parameters": parameters,
        "formulas": formulas,
        "hasSavedData": r.has_saved_data,
        "subreports": nested,
    })
}

/// `get_subreports` — recursive tree of subreports with link wiring and data summaries.
pub fn get_subreports(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let cached = cache.load(path_arg)?;
    let subs: Vec<Value> = cached
        .report()
        .subreports
        .iter()
        .map(summarize_subreport)
        .collect();
    Ok(json!({
        "path": cached.path.display().to_string(),
        "count": subs.len(),
        "subreports": subs,
    }))
}

/// `get_saved_data` — inspect saved-data schema and paginated rows stored inside a `.rpt`.
pub fn get_saved_data(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let offset = opt_usize(args, "offset")?.unwrap_or(0);
    let limit = opt_usize(args, "limit")?.unwrap_or(50).clamp(1, 500);

    let cached = cache.load(path_arg)?;
    let report = cached.report();
    let status = cached
        .rpt()
        .map(|r| format!("{:?}", r.decode_coverage().saved_data))
        .unwrap_or_else(|| "NotApplicableKdl".to_string());

    let Some(saved) = &report.saved_data else {
        return Ok(json!({
            "path": cached.path.display().to_string(),
            "hasSavedData": report.has_saved_data,
            "savedDataStatus": status,
            "columns": [],
            "totalRows": 0,
            "rows": [],
        }));
    };

    let columns: Vec<Value> = saved
        .columns
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "valueType": format!("{:?}", c.value_type),
            })
        })
        .collect();

    let total_rows = saved.rows.len();
    let end = offset.saturating_add(limit).min(total_rows);
    let rows: Vec<&Vec<Option<String>>> = if offset < total_rows {
        saved.rows[offset..end].iter().collect()
    } else {
        Vec::new()
    };

    Ok(json!({
        "path": cached.path.display().to_string(),
        "hasSavedData": report.has_saved_data,
        "savedDataStatus": status,
        "recordCountHeader": saved.record_count,
        "totalRows": total_rows,
        "offset": offset,
        "limit": limit,
        "truncated": end < total_rows,
        "columns": columns,
        "rows": rows,
    }))
}

fn non_empty_formula(f: Option<&rpt_reader::model::Formula>) -> Option<&str> {
    f.map(|x| x.0.as_str()).filter(|s| !s.trim().is_empty())
}

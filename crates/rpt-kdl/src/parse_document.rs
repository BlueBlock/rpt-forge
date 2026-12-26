//! KDL → [`Report`] document skeleton parser (the inverse of [`crate::document`]).

use kdl::{KdlDocument, KdlNode, KdlValue};
use rpt_model::{
    Area, AreaFormat, AreaSectionKind, CommandParameter, ConnectionInfo, CustomFunction,
    DataDefinition, Database, DbFieldDef, DynamicLovBinding, Embed, FieldDef, FieldKindData,
    Formula, FormulaField, FormulaVariable, Group, GroupAreaFormat, GroupCondition,
    HierarchicalGroupOptions, HierarchicalGroupValue, MultiColumn, PageMargins, ParameterField,
    ParameterRange, ParameterValue, PrintOptions, PromptDefinition, PromptGroup, Report,
    ReportAlert, ReportDefinition, ReportOptions, RunningTotalField, Section,
    SectionAreaFormatBase, SectionFormat, Sort, SortKind, SpecialField, SqlExpressionField,
    Subreport, SubreportLink, SummaryField, SummaryInfo, Table, TableLink, TopBottomNSort, Twips,
};

use crate::error::Error;
use crate::parse_enums as enums;
use crate::parse_format as format;
use crate::parse_objects::parse_object_node;
use crate::parse_util::{
    children, flag, opt_color_prop, opt_int_prop, opt_str_arg, opt_str_prop, opt_twips_prop,
    parse_authoring_version, prop, req_str_arg, str_prop_or_empty, twips_prop_or_zero,
};

/// Parse a top-level [`KdlDocument`] into a [`Report`], hydrating picture assets via `resolver`.
pub(crate) fn parse_document(
    doc: &KdlDocument,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Report, Error> {
    let mut report_node = None;
    for node in doc.nodes() {
        match node.name().value() {
            "report" if report_node.is_none() => report_node = Some(node),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "document".to_string(),
                });
            }
        }
    }
    let root = report_node.ok_or_else(|| Error::MissingNode {
        expected: "report",
        context: "document".to_string(),
    })?;
    let initial_prefix = match opt_str_prop(root, "assets-dir")? {
        Some(raw) => match crate::assets::normalize_assets_dir(raw, "report", "assets-dir")? {
            Some(dir) => format!("{dir}/"),
            None => String::new(),
        },
        None => String::new(),
    };
    parse_report_node(root, &initial_prefix, resolver)
}

/// Parse one `report` node (main report or embedded subreport).
fn parse_report_node(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Report, Error> {
    let mut report = Report::default();
    if let Some(v) = opt_int_prop::<u16>(node, "version", "u16")? {
        report.version = v;
    }
    if let Some(s) = opt_str_prop(node, "authored-by")? {
        report.authoring_version = parse_authoring_version(s)?;
    }
    report.has_saved_data = flag(node, "saved-data")?;

    let mut sub_index: usize = 0;
    for child in children(node) {
        match child.name().value() {
            "info" => report.summary_info = parse_info_node(child)?,
            "page" => report.print_options = parse_page_node(child)?,
            "report-options" => report.report_options = parse_report_options_node(child)?,
            "database" => report.database = parse_database_node(child)?,
            "fields" => parse_fields_node(child, &mut report.data_definition)?,
            "select-records" => {
                report.data_definition.record_selection = Some(Formula(
                    req_str_arg(child, 0, "record selection formula")?.to_string(),
                ));
            }
            "select-groups" => {
                report.data_definition.group_selection = Some(Formula(
                    req_str_arg(child, 0, "group selection formula")?.to_string(),
                ));
            }
            "select-saved" => {
                report.data_definition.saved_data_filter = Some(Formula(
                    req_str_arg(child, 0, "saved data filter")?.to_string(),
                ));
            }
            "group" => report.data_definition.groups.push(parse_group_node(child)?),
            "record-sort" => {
                report
                    .data_definition
                    .record_sorts
                    .push(parse_record_sort_node(child)?);
            }
            "variable" => {
                report
                    .data_definition
                    .formula_variables
                    .push(parse_formula_variable_node(child)?);
            }
            "custom-function" => {
                report
                    .data_definition
                    .custom_functions
                    .push(parse_custom_function_node(child)?);
            }
            "alert" => report.data_definition.alerts.push(parse_alert_node(child)?),
            "prompt-group" => {
                report
                    .data_definition
                    .prompt_groups
                    .push(parse_prompt_group_node(child)?);
            }
            "running-total-condition" => {
                report
                    .data_definition
                    .running_total_condition_formulas
                    .push(req_str_arg(child, 0, "running total condition formula")?.to_string());
            }
            "layout" => {
                report.report_definition = parse_layout_node(child, asset_prefix, resolver)?;
            }
            "subreport" => {
                sub_index += 1;
                let sub_prefix = format!("{asset_prefix}sub-{sub_index}/");
                report
                    .subreports
                    .push(parse_subreport_node(child, &sub_prefix, resolver)?);
            }
            "embeds" => report.embeds = parse_embeds_node(child)?,
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "report".to_string(),
                });
            }
        }
    }

    // Reconcile group nesting levels and group area formats onto GroupHeader / GroupFooter areas.
    reconcile_group_areas(&mut report);

    Ok(report)
}

/// Assign `Area.group_level` and sync `Area.format.group` from `DataDefinition.groups`.
fn reconcile_group_areas(report: &mut Report) {
    let mut header_level: usize = 0;
    let footer_count = report
        .report_definition
        .areas
        .iter()
        .filter(|a| a.kind == AreaSectionKind::GroupFooter)
        .count();
    let mut footer_idx: usize = 0;

    for area in &mut report.report_definition.areas {
        match area.kind {
            AreaSectionKind::GroupHeader => {
                area.group_level = Some(header_level);
                if let Some(g) = report.data_definition.groups.get(header_level) {
                    area.format.group = Some(g.area_format);
                }
                header_level += 1;
            }
            AreaSectionKind::GroupFooter => {
                let level = footer_count.saturating_sub(1 + footer_idx);
                area.group_level = Some(level);
                if let Some(g) = report.data_definition.groups.get(level) {
                    area.format.group = Some(g.area_format);
                }
                footer_idx += 1;
            }
            _ => {}
        }
    }
}

fn parse_embeds_node(node: &KdlNode) -> Result<Vec<Embed>, Error> {
    let mut out = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "embed" => {
                let name = req_str_arg(child, 0, "embed name")?.to_string();
                let size = opt_int_prop::<u64>(child, "size", "u64")?.unwrap_or(0);
                let md5_hash = str_prop_or_empty(child, "md5")?;
                out.push(Embed {
                    name,
                    size,
                    md5_hash,
                });
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "embeds".to_string(),
                });
            }
        }
    }
    Ok(out)
}

fn parse_info_node(node: &KdlNode) -> Result<SummaryInfo, Error> {
    Ok(SummaryInfo {
        title: str_prop_or_empty(node, "title")?,
        subject: str_prop_or_empty(node, "subject")?,
        author: str_prop_or_empty(node, "author")?,
        comments: str_prop_or_empty(node, "comments")?,
        keywords: str_prop_or_empty(node, "keywords")?,
        created: opt_int_prop::<u64>(node, "created", "u64")?,
        last_saved: opt_int_prop::<u64>(node, "last-saved", "u64")?,
        save_with_preview: flag(node, "save-with-preview")?,
        ..Default::default()
    })
}

fn parse_page_node(node: &KdlNode) -> Result<PrintOptions, Error> {
    let mut po = PrintOptions::default();
    if let Some(v) = prop(node, "orientation") {
        po.paper_orientation = enums::paper_orientation(node, "orientation", v)?;
    }
    if let Some(v) = prop(node, "paper") {
        po.paper_size = enums::paper_size(node, "paper", v)?;
    }
    if let Some(v) = prop(node, "source") {
        po.paper_source = enums::paper_source(node, "source", v)?;
    }
    if let Some(v) = prop(node, "duplex") {
        po.printer_duplex = enums::printer_duplex(node, "duplex", v)?;
    }
    po.content_width = twips_prop_or_zero(node, "content-width")?;
    po.content_height = twips_prop_or_zero(node, "content-height")?;
    po.margins = PageMargins {
        left: twips_prop_or_zero(node, "margin-left")?,
        right: twips_prop_or_zero(node, "margin-right")?,
        top: twips_prop_or_zero(node, "margin-top")?,
        bottom: twips_prop_or_zero(node, "margin-bottom")?,
    };
    po.printer_name = str_prop_or_empty(node, "printer")?;
    po.driver_name = opt_str_prop(node, "driver")?.map(str::to_string);
    po.port_name = opt_str_prop(node, "port")?.map(str::to_string);

    for child in children(node) {
        match child.name().value() {
            "columns" => {
                po.multi_column = Some(MultiColumn {
                    columns: opt_int_prop::<u16>(child, "count", "u16")?.unwrap_or(1),
                    column_width: twips_prop_or_zero(child, "width")?,
                    gap_h: twips_prop_or_zero(child, "gap-h")?,
                    gap_v: twips_prop_or_zero(child, "gap-v")?,
                    across_then_down: flag(child, "across-then-down")?,
                });
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "page".to_string(),
                });
            }
        }
    }
    Ok(po)
}

fn parse_report_options_node(node: &KdlNode) -> Result<ReportOptions, Error> {
    Ok(ReportOptions {
        save_data_with_report: flag(node, "save-data")?,
        save_summaries_with_report: flag(node, "save-summaries")?,
        save_preview_picture: flag(node, "save-preview")?,
        use_dummy_data: flag(node, "use-dummy-data")?,
        enable_verify_on_every_print: false,
        convert_null_field_to_default: flag(node, "convert-null-field-to-default")?,
        convert_other_nulls_to_default: flag(node, "convert-other-nulls-to-default")?,
        initial_data_context: opt_str_prop(node, "initial-data-context")?.map(str::to_string),
        initial_report_part_name: opt_str_prop(node, "initial-report-part")?.map(str::to_string),
    })
}

fn parse_database_node(node: &KdlNode) -> Result<Database, Error> {
    let mut db = Database::default();
    for child in children(node) {
        match child.name().value() {
            "table" => db.tables.push(parse_table_node(child)?),
            "link" => db.links.push(parse_link_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "database".to_string(),
                });
            }
        }
    }
    Ok(db)
}

fn parse_table_node(node: &KdlNode) -> Result<Table, Error> {
    let name = req_str_arg(node, 0, "table name")?.to_string();
    let alias = opt_str_prop(node, "alias")?
        .map(str::to_string)
        .unwrap_or_else(|| name.clone());
    let class_name = opt_str_prop(node, "class")?.map(str::to_string);
    let qualified_name = opt_str_prop(node, "qualified")?.map(str::to_string);
    let mut connection = ConnectionInfo::default();
    let mut data_fields = Vec::new();
    let mut command_text = None;
    let mut parameters = Vec::new();

    for child in children(node) {
        match child.name().value() {
            "connection" => connection = parse_connection_node(child)?,
            "column" => data_fields.push(parse_table_column_node(child)?),
            "command" => {
                command_text = Some(req_str_arg(child, 0, "command SQL text")?.to_string());
            }
            "parameter" => parameters.push(parse_command_parameter_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "table".to_string(),
                });
            }
        }
    }

    Ok(Table {
        name,
        alias,
        class_name,
        qualified_name,
        connection,
        data_fields,
        command_text,
        parameters,
    })
}

fn parse_command_parameter_node(node: &KdlNode) -> Result<CommandParameter, Error> {
    let name = req_str_arg(node, 0, "command parameter name")?.to_string();
    let value_type = match prop(node, "value-type") {
        Some(v) => enums::field_value_type(node, "value-type", v)?,
        None => Default::default(),
    };
    Ok(CommandParameter { name, value_type })
}

fn parse_table_column_node(node: &KdlNode) -> Result<DbFieldDef, Error> {
    let name = req_str_arg(node, 0, "column name")?.to_string();
    let value_type = match prop(node, "value-type") {
        Some(v) => enums::field_value_type(node, "value-type", v)?,
        None => Default::default(),
    };
    let length = opt_int_prop::<i32>(node, "length", "i32")?.unwrap_or(0);
    let short_name = opt_str_prop(node, "short-name")?.map(str::to_string);
    let long_name = opt_str_prop(node, "long-name")?.map(str::to_string);
    let description = opt_str_prop(node, "description")?.map(str::to_string);
    Ok(DbFieldDef {
        name,
        value_type,
        length,
        short_name,
        long_name,
        description,
    })
}

fn parse_connection_node(node: &KdlNode) -> Result<ConnectionInfo, Error> {
    let kind = match prop(node, "kind") {
        Some(v) => enums::connection_kind(node, "kind", v)?,
        None => Default::default(),
    };
    let user_name = opt_str_prop(node, "user")?.map(str::to_string);
    let mut attributes = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "attr" => {
                let k = req_str_arg(child, 0, "attribute key")?.to_string();
                let v = req_str_arg(child, 1, "attribute value")?.to_string();
                attributes.push((k, v));
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "connection".to_string(),
                });
            }
        }
    }
    Ok(ConnectionInfo {
        user_name,
        kind,
        attributes,
    })
}

fn parse_link_node(node: &KdlNode) -> Result<TableLink, Error> {
    let source_table_alias = req_str_arg(node, 0, "source table alias")?.to_string();
    let target_table_alias = req_str_arg(node, 1, "target table alias")?.to_string();
    let join_kind = match prop(node, "join") {
        Some(v) => enums::table_join_kind(node, "join", v)?,
        None => Default::default(),
    };
    let operator = match prop(node, "op") {
        Some(v) => enums::table_link_operator(node, "op", v)?,
        None => Default::default(),
    };
    let mut source_fields = Vec::new();
    let mut target_fields = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "on" => {
                source_fields.push(req_str_arg(child, 0, "source join field")?.to_string());
                target_fields.push(req_str_arg(child, 1, "target join field")?.to_string());
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "link".to_string(),
                });
            }
        }
    }
    Ok(TableLink {
        join_kind,
        operator,
        source_table_alias,
        target_table_alias,
        source_fields,
        target_fields,
    })
}

fn parse_fields_node(node: &KdlNode, dd: &mut DataDefinition) -> Result<(), Error> {
    for child in children(node) {
        dd.field_definitions.push(parse_field_def_node(child)?);
    }
    Ok(())
}

fn parse_field_def_node(node: &KdlNode) -> Result<FieldDef, Error> {
    let name = req_str_arg(node, 0, "field name")?.to_string();
    let value_type = match prop(node, "value-type") {
        Some(v) => enums::field_value_type(node, "value-type", v)?,
        None => Default::default(),
    };
    let length = opt_int_prop::<i32>(node, "length", "i32")?.unwrap_or(0);
    let formula_form = opt_str_prop(node, "formula-form")?.map(str::to_string);
    let heading_text = opt_str_prop(node, "heading")?.map(str::to_string);
    let description = opt_str_prop(node, "description")?.map(str::to_string);
    let long_name = opt_str_prop(node, "long-name")?.map(str::to_string);
    let short_name = opt_str_prop(node, "short-name")?.map(str::to_string);

    let kind = match node.name().value() {
        "formula" => FieldKindData::Formula(parse_formula_field(node)?),
        "parameter" => FieldKindData::Parameter(Box::new(parse_parameter_field(node)?)),
        "summary" => FieldKindData::Summary(parse_summary_field(node)?),
        "running-total" => FieldKindData::RunningTotal(parse_running_total_field(node)?),
        "sql-expression" => FieldKindData::SqlExpression(SqlExpressionField {
            text: opt_str_arg(node, 1)?.unwrap_or("").to_string(),
        }),
        "special" => FieldKindData::Special(SpecialField {
            special_type: match prop(node, "type") {
                Some(v) => enums::special_field_type(node, "type", v)?,
                None => Default::default(),
            },
        }),
        other => {
            return Err(Error::UnexpectedNode {
                found: other.to_string(),
                context: "fields".to_string(),
            });
        }
    };

    Ok(FieldDef {
        name,
        value_type,
        length,
        formula_form,
        heading_text,
        description,
        long_name,
        short_name,
        kind,
    })
}

fn parse_formula_field(node: &KdlNode) -> Result<FormulaField, Error> {
    let text = Formula(opt_str_arg(node, 1)?.unwrap_or("").to_string());
    let syntax = match prop(node, "syntax") {
        Some(v) => enums::formula_syntax(node, "syntax", v)?,
        None => Default::default(),
    };
    let null_treatment = match prop(node, "null-treatment") {
        Some(v) => enums::formula_null_treatment(node, "null-treatment", v)?,
        None => Default::default(),
    };
    let options = opt_int_prop::<i32>(node, "options", "i32")?.unwrap_or(0);
    let number_of_bytes = opt_int_prop::<i32>(node, "bytes", "i32")?.unwrap_or(0);
    Ok(FormulaField {
        text,
        options,
        number_of_bytes,
        syntax,
        null_treatment,
    })
}

fn parse_parameter_field(node: &KdlNode) -> Result<ParameterField, Error> {
    let mut pf = ParameterField::default();
    if let Some(v) = prop(node, "kind") {
        pf.value_kind = enums::parameter_value_kind(node, "kind", v)?;
    }
    if let Some(v) = prop(node, "discrete-or-range") {
        pf.discrete_or_range_kind = enums::discrete_or_range_kind(node, "discrete-or-range", v)?;
    }
    if let Some(v) = prop(node, "type") {
        pf.parameter_type = enums::parameter_type(node, "type", v)?;
    }
    pf.prompt_text = opt_str_prop(node, "prompt")?.map(str::to_string);
    pf.report_name = opt_str_prop(node, "report")?.map(str::to_string);
    pf.edit_mask = opt_str_prop(node, "edit-mask")?.map(str::to_string);
    pf.allow_multiple_values = flag(node, "allow-multiple")?;
    pf.allow_null_value = flag(node, "allow-null")?;
    pf.allow_custom_values = flag(node, "allow-custom")?;
    pf.allow_editing_default_value = flag(node, "allow-editing-default")?;
    pf.optional_prompt = flag(node, "optional")?;
    pf.has_current_value = flag(node, "has-current-value")?;
    pf.show_on_panel = flag(node, "show-on-panel")?;
    pf.editable_on_panel = flag(node, "editable-on-panel")?;
    if let Some(v) = prop(node, "display") {
        pf.default_value_display_type = enums::parameter_display_type(node, "display", v)?;
    }
    if let Some(v) = prop(node, "sort") {
        pf.default_value_sort_order = enums::parameter_sort_order(node, "sort", v)?;
    }
    pf.prompt_group = opt_str_prop(node, "prompt-group")?.map(str::to_string);
    pf.part_of_group = flag(node, "part-of-group")?;
    pf.mutually_exclusive_group = flag(node, "mutually-exclusive")?;

    for child in children(node) {
        match child.name().value() {
            "default" => pf.default_values.push(parse_param_value_node(child)?),
            "current" => pf.current_values.push(parse_param_value_node(child)?),
            "initial" => pf.initial_values.push(parse_param_value_node(child)?),
            "dynamic-lov" => pf.dynamic_lov = Some(parse_dynamic_lov_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "parameter".to_string(),
                });
            }
        }
    }
    Ok(pf)
}

fn parse_param_value_node(node: &KdlNode) -> Result<ParameterValue, Error> {
    let value = opt_str_arg(node, 0)?.unwrap_or("").to_string();
    let description = opt_str_prop(node, "description")?.map(str::to_string);
    let range = if let Some(end_value) = opt_str_prop(node, "end")? {
        let lower_bound = match prop(node, "lower-bound") {
            Some(v) => enums::range_bound_type(node, "lower-bound", v)?,
            None => Default::default(),
        };
        let upper_bound = match prop(node, "upper-bound") {
            Some(v) => enums::range_bound_type(node, "upper-bound", v)?,
            None => Default::default(),
        };
        Some(ParameterRange {
            end_value: end_value.to_string(),
            lower_bound,
            upper_bound,
        })
    } else {
        None
    };
    Ok(ParameterValue {
        value,
        description,
        range,
    })
}

fn parse_dynamic_lov_node(node: &KdlNode) -> Result<DynamicLovBinding, Error> {
    let source_kind = match prop(node, "source-kind") {
        Some(v) => enums::lov_source_kind(node, "source-kind", v)?,
        None => Default::default(),
    };
    Ok(DynamicLovBinding {
        source_kind,
        source: str_prop_or_empty(node, "source")?,
        value_field: str_prop_or_empty(node, "value-field")?,
        description_field: str_prop_or_empty(node, "description-field")?,
    })
}

fn parse_summary_field(node: &KdlNode) -> Result<SummaryField, Error> {
    let operation = match prop(node, "op") {
        Some(v) => enums::summary_operation(node, "op", v)?,
        None => Default::default(),
    };
    Ok(SummaryField {
        operation,
        summarized_field: str_prop_or_empty(node, "of")?,
        secondary_summarized_field: str_prop_or_empty(node, "second")?,
        operation_parameter: opt_int_prop::<i32>(node, "n", "i32")?.unwrap_or(0),
        group_index: opt_int_prop::<i32>(node, "group", "i32")?,
        is_percentage_summary: flag(node, "percentage")?,
        second_group_for_percentage: opt_int_prop::<i32>(node, "percentage-of-group", "i32")?,
    })
}

fn parse_running_total_field(node: &KdlNode) -> Result<RunningTotalField, Error> {
    let operation = match prop(node, "op") {
        Some(v) => enums::summary_operation(node, "op", v)?,
        None => Default::default(),
    };
    let evaluation = match prop(node, "evaluate") {
        Some(v) => enums::evaluation_condition(node, "evaluate", v)?,
        None => Default::default(),
    };
    let reset = match prop(node, "reset") {
        Some(v) => enums::reset_condition(node, "reset", v)?,
        None => Default::default(),
    };
    Ok(RunningTotalField {
        operation,
        summarized_field: str_prop_or_empty(node, "of")?,
        secondary_summarized_field: str_prop_or_empty(node, "second")?,
        operation_parameter: opt_int_prop::<i32>(node, "n", "i32")?.unwrap_or(0),
        evaluation,
        reset,
        on_change_field: str_prop_or_empty(node, "on-change")?,
    })
}

fn parse_group_node(node: &KdlNode) -> Result<Group, Error> {
    let condition_field = str_prop_or_empty(node, "on")?;
    let direction = match prop(node, "dir") {
        Some(v) => enums::sort_direction(node, "dir", v)?,
        None => Default::default(),
    };
    let sort_field = opt_str_prop(node, "sort-field")?
        .map(str::to_string)
        .unwrap_or_else(|| condition_field.clone());
    let date_condition = match opt_str_prop(node, "date")? {
        Some(tok) => Some(
            GroupCondition::from_token(tok).ok_or_else(|| Error::UnknownEnum {
                node: "group".to_string(),
                key: "date".to_string(),
                enum_name: "GroupCondition",
                value: tok.to_string(),
            })?,
        ),
        None => None,
    };
    let area_format = GroupAreaFormat {
        keep_group_together: flag(node, "keep-together")?,
        repeat_group_header: flag(node, "repeat-header")?,
        visible_groups_per_page: opt_int_prop::<i32>(node, "visible-per-page", "i32")?.unwrap_or(0),
    };

    let mut topn = None;
    let mut hierarchical = Vec::new();
    let mut hierarchical_options = None;
    for child in children(node) {
        match child.name().value() {
            "top-n" => {
                topn = Some(TopBottomNSort {
                    number_of_groups: opt_int_prop::<u16>(child, "number", "u16")?.unwrap_or(0),
                    discard_others: flag(child, "discard-others")?,
                    not_in_topn_name: str_prop_or_empty(child, "others")?,
                    with_ties: flag(child, "with-ties")?,
                });
            }
            "specified-value" => {
                hierarchical.push(HierarchicalGroupValue {
                    value_name: req_str_arg(child, 0, "specified value name")?.to_string(),
                    condition: req_str_arg(child, 1, "specified value condition")?.to_string(),
                });
            }
            "hierarchy" => {
                hierarchical_options = Some(HierarchicalGroupOptions {
                    enabled: flag(child, "enabled")?,
                    parent_id_field: str_prop_or_empty(child, "parent")?,
                    instance_id_field: str_prop_or_empty(child, "instance")?,
                    group_indent: twips_prop_or_zero(child, "indent")?,
                });
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "group".to_string(),
                });
            }
        }
    }

    Ok(Group {
        condition_field,
        sort: Sort {
            field: sort_field,
            direction,
            kind: SortKind::GroupSortField,
            topn,
        },
        options: Default::default(),
        date_condition,
        area_format,
        hierarchical,
        hierarchical_options,
    })
}

fn parse_record_sort_node(node: &KdlNode) -> Result<Sort, Error> {
    let field = req_str_arg(node, 0, "sort field")?.to_string();
    let direction = match prop(node, "dir") {
        Some(v) => enums::sort_direction(node, "dir", v)?,
        None => Default::default(),
    };
    Ok(Sort {
        field,
        direction,
        kind: SortKind::RecordSortField,
        topn: None,
    })
}

fn parse_formula_variable_node(node: &KdlNode) -> Result<FormulaVariable, Error> {
    let name = req_str_arg(node, 0, "variable name")?.to_string();
    let scope = match prop(node, "scope") {
        Some(v) => enums::formula_variable_scope(node, "scope", v)?,
        None => Default::default(),
    };
    let value_type = match prop(node, "value-type") {
        Some(v) => enums::field_value_type(node, "value-type", v)?,
        None => Default::default(),
    };
    Ok(FormulaVariable {
        name,
        value_type,
        scope,
    })
}

fn parse_custom_function_node(node: &KdlNode) -> Result<CustomFunction, Error> {
    let name = req_str_arg(node, 0, "custom function name")?.to_string();
    let text = req_str_arg(node, 1, "custom function body")?.to_string();
    let syntax = match prop(node, "syntax") {
        Some(v) => enums::formula_syntax(node, "syntax", v)?,
        None => Default::default(),
    };
    Ok(CustomFunction { name, syntax, text })
}

fn parse_alert_node(node: &KdlNode) -> Result<ReportAlert, Error> {
    let name = req_str_arg(node, 0, "alert name")?.to_string();
    let condition = Formula(str_prop_or_empty(node, "condition")?);
    let condition_syntax = match prop(node, "condition-syntax") {
        Some(v) => enums::formula_syntax(node, "condition-syntax", v)?,
        None => Default::default(),
    };
    let message_formula = opt_str_prop(node, "message")?.map(|s| Formula(s.to_string()));
    let message_syntax = match prop(node, "message-syntax") {
        Some(v) => enums::formula_syntax(node, "message-syntax", v)?,
        None => Default::default(),
    };
    Ok(ReportAlert {
        name,
        condition,
        condition_syntax,
        message_formula,
        message_syntax,
    })
}

fn parse_prompt_group_node(node: &KdlNode) -> Result<PromptGroup, Error> {
    let name = req_str_arg(node, 0, "prompt group name")?.to_string();
    let id = str_prop_or_empty(node, "id")?;
    let description = opt_str_prop(node, "description")?.map(str::to_string);
    let hidden = flag(node, "hidden")?;
    let mut prompts = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "prompt" => prompts.push(parse_prompt_definition_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "prompt-group".to_string(),
                });
            }
        }
    }
    Ok(PromptGroup {
        id,
        name,
        description,
        hidden,
        prompts,
    })
}

fn parse_prompt_definition_node(node: &KdlNode) -> Result<PromptDefinition, Error> {
    let name = req_str_arg(node, 0, "prompt name")?.to_string();
    let value_kind = match prop(node, "kind") {
        Some(v) => enums::parameter_value_kind(node, "kind", v)?,
        None => Default::default(),
    };
    Ok(PromptDefinition {
        name,
        field_id: opt_str_prop(node, "field-id")?.map(str::to_string),
        description: opt_str_prop(node, "description")?.map(str::to_string),
        value_kind,
        nullable: flag(node, "nullable")?,
        allow_multiple_values: flag(node, "allow-multiple")?,
        allow_discrete_values: flag(node, "allow-discrete")?,
        allow_range_values: flag(node, "allow-range")?,
        allow_custom_values: flag(node, "allow-custom")?,
        has_range_limit: flag(node, "has-range-limit")?,
        min_value: opt_str_prop(node, "min")?.map(str::to_string),
        max_value: opt_str_prop(node, "max")?.map(str::to_string),
        edit_mask: opt_str_prop(node, "edit-mask")?.map(str::to_string),
        is_password: flag(node, "password")?,
        value_required: flag(node, "required")?,
    })
}

fn parse_layout_node(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<ReportDefinition, Error> {
    let kind = match prop(node, "kind") {
        Some(v) => enums::report_kind(node, "kind", v)?,
        None => Default::default(),
    };
    let style = match prop(node, "style") {
        Some(v) => enums::report_style(node, "style", v)?,
        None => Default::default(),
    };
    let mut areas = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "area" => areas.push(parse_area_node(child, asset_prefix, resolver)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "layout".to_string(),
                });
            }
        }
    }
    Ok(ReportDefinition { kind, style, areas })
}

fn parse_base_format_flags(node: &KdlNode) -> Result<SectionAreaFormatBase, Error> {
    Ok(SectionAreaFormatBase {
        keep_together: flag(node, "keep-together")?,
        new_page_before: flag(node, "new-page-before")?,
        new_page_after: flag(node, "new-page-after")?,
        print_at_bottom_of_page: flag(node, "print-at-bottom")?,
        reset_page_number_after: flag(node, "reset-page-number-after")?,
        suppress: flag(node, "suppress")?,
    })
}

fn parse_area_node(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Area, Error> {
    let args = crate::parse_util::positional_args(node);
    let first_arg = args.first().copied();

    let (kind, name) = if let Some(kv) = prop(node, "kind") {
        let kind = enums::area_section_kind(node, "kind", kv)?;
        let name = match first_arg {
            Some(KdlValue::String(s)) => {
                // When the exporter had an empty name, it emitted the kind token as arg #0
                // alongside `kind=<token>`.
                if crate::enums::area_section_kind(kind) == KdlValue::String(s.clone()) {
                    String::new()
                } else {
                    s.clone()
                }
            }
            Some(KdlValue::Integer(_)) | None => String::new(),
            Some(other) => {
                return Err(Error::InvalidValue {
                    node: "area".to_string(),
                    key: "arg #0".to_string(),
                    expected: "string",
                    found: other.to_string(),
                });
            }
        };
        (kind, name)
    } else {
        let name = match first_arg {
            Some(KdlValue::String(s)) => s.clone(),
            Some(other) => {
                return Err(Error::InvalidValue {
                    node: "area".to_string(),
                    key: "arg #0".to_string(),
                    expected: "area name",
                    found: other.to_string(),
                });
            }
            None => String::new(),
        };
        let kind = enums::infer_area_kind_from_name(&name).unwrap_or_default();
        (kind, name)
    };

    let format = AreaFormat {
        base: parse_base_format_flags(node)?,
        hide_for_drill_down: flag(node, "hide-for-drill-down")?,
        visible_records_per_page: opt_int_prop::<i32>(node, "visible-records-per-page", "i32")?
            .unwrap_or(0),
        clamp_page_footer: flag(node, "clamp-page-footer")?,
        group: Default::default(),
    };

    let mut sections = Vec::new();
    let mut condition_formulas = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "section" => {
                sections.push(parse_section_node(child, kind, asset_prefix, resolver)?);
            }
            "when" => condition_formulas.push(format::parse_when_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "area".to_string(),
                });
            }
        }
    }

    Ok(Area {
        kind,
        name,
        group_level: None,
        format,
        sections,
        condition_formulas,
    })
}

fn parse_section_node(
    node: &KdlNode,
    area_kind: AreaSectionKind,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Section, Error> {
    let name = opt_str_arg(node, 0)?.unwrap_or("").to_string();
    let height = opt_twips_prop(node, "height")?.unwrap_or(Twips(0));
    let width = opt_twips_prop(node, "width")?.unwrap_or(Twips(0));
    let page_orientation = match prop(node, "orientation") {
        Some(v) => Some(enums::paper_orientation(node, "orientation", v)?),
        None => None,
    };
    let format = SectionFormat {
        base: parse_base_format_flags(node)?,
        suppress_if_blank: flag(node, "suppress-if-blank")?,
        underlay_section: flag(node, "underlay")?,
        css_class: opt_str_prop(node, "css-class")?.map(str::to_string),
        page_orientation,
        background_color: opt_color_prop(node, "background")?,
    };

    let mut objects = Vec::new();
    let mut condition_formulas = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "when" => condition_formulas.push(format::parse_when_node(child)?),
            _ => objects.push(parse_object_node(child, asset_prefix, resolver)?),
        }
    }

    Ok(Section {
        kind: area_kind,
        name,
        height,
        width,
        format,
        objects,
        condition_formulas,
    })
}

fn parse_subreport_node(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Subreport, Error> {
    let name = req_str_arg(node, 0, "subreport name")?.to_string();
    let mut links = Vec::new();
    let mut inner_report = None;
    for child in children(node) {
        match child.name().value() {
            "link" => {
                links.push(SubreportLink {
                    main_report_field: str_prop_or_empty(child, "main")?,
                    subreport_field: str_prop_or_empty(child, "sub")?,
                    linked_parameter: opt_str_prop(child, "param")?.map(str::to_string),
                });
            }
            "report" if inner_report.is_none() => {
                inner_report = Some(parse_report_node(child, asset_prefix, resolver)?);
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "subreport".to_string(),
                });
            }
        }
    }
    let report = inner_report.ok_or_else(|| Error::MissingNode {
        expected: "report",
        context: format!("subreport `{name}`"),
    })?;
    Ok(Subreport {
        name,
        report: Box::new(report),
        links,
    })
}

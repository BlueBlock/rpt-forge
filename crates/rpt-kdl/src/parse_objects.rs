//! KDL → [`ReportObject`] parser (the inverse of [`crate::objects`]).

use kdl::{KdlNode, KdlValue};
use rpt_model::{
    Alignment, BlobFieldObject, Border, BoxShape, ChartDefinition, ChartDivisionMethod,
    ChartElementFont, ChartNumberFormat, ChartObject, CommonFieldFormat, Conditioned,
    CrossTabCellFormat, CrossTabDimension, CrossTabGridFormat, CrossTabGridOptions, CrossTabObject,
    DrawingShape, FieldFormat, FieldHeadingObject, FieldObject, Formula, GroupCondition,
    HighlightCondition, Hyperlink, LineShape, MapObject, ObjectFormat, Paragraph, PictureObject,
    Rect, ReportObject, ReportObjectKind, SubreportLink, SubreportObject, TextObject,
    TextRotationAngle, TextRun, Twips,
};

use crate::error::Error;
use crate::objects::CHART_ELEMENT_FONT_SLOTS;
use crate::parse_enums as enums;
use crate::parse_format as format;
use crate::parse_util::{
    children, flag, opt_color_prop, opt_f64_prop, opt_int_prop, opt_str_arg, opt_str_prop,
    opt_twips_prop, prop, req_str_arg, req_str_prop, req_val_arg, str_prop_or_empty,
    twips_prop_or_zero, val_to_int,
};

/// Parse one object node inside a `section`.
pub(crate) fn parse_object_node(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<ReportObject, Error> {
    let name = opt_str_arg(node, 0)?.unwrap_or("").to_string();
    let (format, border, rest_children) = parse_common(node)?;

    let (bounds, kind) = match node.name().value() {
        "field" => (
            parse_xywh(node)?,
            ReportObjectKind::Field(Box::new(parse_field(node, &rest_children)?)),
        ),
        "text" => (
            parse_xywh(node)?,
            ReportObjectKind::Text(parse_text(node, &rest_children)?),
        ),
        "field-heading" => (
            parse_xywh(node)?,
            ReportObjectKind::FieldHeading(parse_field_heading(node, &rest_children)?),
        ),
        "line" => {
            let (bounds, shape) = parse_drawing_bounds_and_shape(node)?;
            ensure_no_extra(&rest_children, "line")?;
            (bounds, ReportObjectKind::Line(LineShape { shape }))
        }
        "box" => {
            let (bounds, shape) = parse_drawing_bounds_and_shape(node)?;
            ensure_no_extra(&rest_children, "box")?;
            let corner_ellipse_width = twips_prop_or_zero(node, "corner-width")?;
            let corner_ellipse_height = twips_prop_or_zero(node, "corner-height")?;
            (
                bounds,
                ReportObjectKind::Box(BoxShape {
                    shape,
                    corner_ellipse_width,
                    corner_ellipse_height,
                }),
            )
        }
        "picture" => {
            ensure_no_extra(&rest_children, "picture")?;
            (
                parse_xywh(node)?,
                ReportObjectKind::Picture(parse_picture(node, asset_prefix, resolver)?),
            )
        }
        "subreport-object" => (
            parse_xywh(node)?,
            ReportObjectKind::Subreport(parse_subreport_object(node, &rest_children)?),
        ),
        "blob-field" => {
            ensure_no_extra(&rest_children, "blob-field")?;
            let data_source = req_str_prop(node, "src")?.to_string();
            (
                parse_xywh(node)?,
                ReportObjectKind::BlobField(BlobFieldObject { data_source }),
            )
        }
        "chart" => (
            parse_xywh(node)?,
            ReportObjectKind::Chart(Box::new(parse_chart(node, &rest_children)?)),
        ),
        "crosstab" => (
            parse_xywh(node)?,
            ReportObjectKind::CrossTab(parse_crosstab(node, &rest_children)?),
        ),
        "map" => (
            parse_xywh(node)?,
            ReportObjectKind::Map(parse_map(node, &rest_children)?),
        ),
        "raw" => {
            ensure_no_extra(&rest_children, "raw")?;
            (parse_xywh(node)?, parse_raw_kind(node)?)
        }
        other => {
            return Err(Error::UnexpectedNode {
                found: other.to_string(),
                context: "section".to_string(),
            });
        }
    };

    Ok(ReportObject {
        name,
        bounds,
        border,
        format,
        kind,
        origin: Default::default(),
    })
}

fn ensure_no_extra(extra: &[&KdlNode], context: &str) -> Result<(), Error> {
    if let Some(first) = extra.first() {
        return Err(Error::UnexpectedNode {
            found: first.name().value().to_string(),
            context: context.to_string(),
        });
    }
    Ok(())
}

fn parse_xywh(node: &KdlNode) -> Result<Rect, Error> {
    Ok(Rect {
        left: twips_prop_or_zero(node, "x")?,
        top: twips_prop_or_zero(node, "y")?,
        width: twips_prop_or_zero(node, "w")?,
        height: twips_prop_or_zero(node, "h")?,
    })
}

fn parse_drawing_bounds_and_shape(node: &KdlNode) -> Result<(Rect, DrawingShape), Error> {
    let left = twips_prop_or_zero(node, "x")?;
    let top = twips_prop_or_zero(node, "y")?;
    let right = twips_prop_or_zero(node, "x2")?;
    let bottom = twips_prop_or_zero(node, "y2")?;
    let end_section_index = opt_int_prop::<u16>(node, "end-section-index", "u16")?.unwrap_or(0);
    let line_thickness = twips_prop_or_zero(node, "thickness")?;
    let extend_to_bottom_of_section = flag(node, "extend-to-bottom")?;

    let width = opt_twips_prop(node, "w")?.unwrap_or_else(|| Twips(right.0.saturating_sub(left.0)));
    let height =
        opt_twips_prop(node, "h")?.unwrap_or_else(|| Twips(bottom.0.saturating_sub(top.0)));
    let bounds = Rect {
        left,
        top,
        width,
        height,
    };
    let shape = DrawingShape {
        right,
        bottom,
        line_thickness,
        extend_to_bottom_of_section,
        end_section_index,
    };
    Ok((bounds, shape))
}

fn parse_common(node: &KdlNode) -> Result<(ObjectFormat, Border, Vec<&KdlNode>), Error> {
    let mut fmt = ObjectFormat {
        can_grow: flag(node, "can-grow")?,
        keep_together: flag(node, "keep-together")?,
        close_at_page_break: flag(node, "close-at-page-break")?,
        ..Default::default()
    };
    if let Some(v) = prop(node, "align") {
        fmt.horizontal_alignment = enums::alignment(node, "align", v)?;
    }
    if let Some(v) = prop(node, "valign") {
        fmt.vertical_alignment = enums::vertical_alignment(node, "valign", v)?;
    }
    fmt.css_class = opt_str_prop(node, "css-class")?.map(str::to_string);
    fmt.tooltip_text = opt_str_prop(node, "tooltip")?.map(str::to_string);
    if let Some(v) = prop(node, "rotate") {
        let deg = val_to_int::<i32>(node, "rotate", v, "i32")?;
        fmt.text_rotation = match deg {
            0 => TextRotationAngle::Rotate0,
            90 => TextRotationAngle::Rotate90,
            270 => TextRotationAngle::Rotate270,
            other => TextRotationAngle::Other(other),
        };
    }
    let suppress_val = flag(node, "suppress")?;
    let suppress_when = opt_str_prop(node, "when")?.map(|s| Formula(s.to_string()));
    if suppress_val || suppress_when.is_some() {
        fmt.suppress = Conditioned {
            value: suppress_val,
            formula: suppress_when,
        };
    }

    let mut border = Border::default();
    let mut rest = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "hyperlink" => {
                let text = opt_str_arg(child, 0)?.unwrap_or("").to_string();
                let kind = match prop(child, "type") {
                    Some(v) => enums::hyperlink_type(child, "type", v)?,
                    None => Default::default(),
                };
                fmt.hyperlink = Some(Hyperlink { text, kind });
            }
            "border" => {
                border = format::parse_border_node(child)?;
            }
            "when" => {
                fmt.condition_formulas.push(format::parse_when_node(child)?);
            }
            _ => rest.push(child),
        }
    }

    Ok((fmt, border, rest))
}

fn parse_field(node: &KdlNode, rest: &[&KdlNode]) -> Result<FieldObject, Error> {
    let mut f = FieldObject {
        data_source: str_prop_or_empty(node, "src")?,
        ..Default::default()
    };
    if let Some(v) = prop(node, "kind") {
        f.ref_kind = enums::field_ref_kind(node, "kind", v)?;
    }
    if let Some(v) = prop(node, "value-type") {
        f.value_type = enums::field_value_type(node, "value-type", v)?;
    }
    f.summary_code = opt_int_prop::<u16>(node, "summary-code", "u16")?;

    let suppress_if_duplicated = flag(node, "suppress-if-duplicated")?;
    let use_system_defaults = flag(node, "use-system-defaults")?;
    let mut has_format = suppress_if_duplicated || use_system_defaults;
    let mut field_fmt = FieldFormat {
        common: CommonFieldFormat {
            suppress_if_duplicated,
            use_system_defaults,
        },
        ..Default::default()
    };

    for child in rest {
        match child.name().value() {
            "font" => f.font_color = format::parse_font_node(child)?,
            "highlight" => f.highlights.push(parse_highlight(child)?),
            _ if try_parse_field_format_child(child, &mut field_fmt)? => {
                has_format = true;
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "field".to_string(),
                });
            }
        }
    }

    if has_format {
        f.format = Some(field_fmt);
    }
    Ok(f)
}

fn parse_highlight(node: &KdlNode) -> Result<HighlightCondition, Error> {
    let op_val = req_val_arg(node, 0, "highlight operator")?;
    let operator = enums::highlight_operator(node, "arg #0", op_val)?;
    let value1 = str_prop_or_empty(node, "value")?;
    let value2 = str_prop_or_empty(node, "value2")?;
    let font_color = opt_color_prop(node, "font-color")?;
    let background_color = opt_color_prop(node, "background-color")?;
    let border_style = match prop(node, "border-style") {
        Some(v) => enums::line_style(node, "border-style", v)?,
        None => rpt_model::LineStyle::NoLine,
    };
    Ok(HighlightCondition {
        operator,
        value1,
        value2,
        font_color,
        background_color,
        border_style,
    })
}

fn parse_text(node: &KdlNode, rest: &[&KdlNode]) -> Result<TextObject, Error> {
    let mut t = TextObject {
        display: str_prop_or_empty(node, "content")?,
        max_lines: opt_int_prop::<i32>(node, "max-lines", "i32")?.unwrap_or(0),
        ..Default::default()
    };
    if let Some(v) = prop(node, "reading-order") {
        t.reading_order = enums::reading_order(node, "reading-order", v)?;
    }

    for child in rest {
        match child.name().value() {
            "font" => t.font_color = format::parse_font_node(child)?,
            "paragraph" => t.paragraphs.push(parse_paragraph(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "text".to_string(),
                });
            }
        }
    }

    // Reconstruct embedded_fields from paragraph runs carrying a field_ref.
    for p in &t.paragraphs {
        for r in &p.runs {
            if let Some(ref field_ref) = r.field_ref {
                t.embedded_fields.push(field_ref.clone());
            }
        }
    }

    // When no explicit `paragraph` children were emitted (plain text), reconstruct paragraphs
    // and `text` from `display` so downstream layout sees the full run structure.
    if t.paragraphs.is_empty() && !t.display.is_empty() {
        t.text = t.display.clone();
        t.paragraphs = t
            .display
            .split('\n')
            .map(|line| Paragraph {
                runs: vec![TextRun {
                    text: line.to_string(),
                    font: None,
                    field_ref: None,
                    character_spacing: Twips(0),
                    format: None,
                }],
                ..Default::default()
            })
            .collect();
    } else if !t.paragraphs.is_empty() {
        // Populate `text` from the last literal run (matching `rpt-reader`'s convention).
        if let Some(last_lit) = t
            .paragraphs
            .iter()
            .flat_map(|p| p.runs.iter())
            .rfind(|r| r.field_ref.is_none())
        {
            t.text = last_lit.text.clone();
        }
        // In a paragraph where some runs carry explicit font overrides and earlier runs omitted
        // their font because they matched the object's base font, restore `Some(base_font)` on
        // the inheriting runs so layout's first-font lookup sees the true leading run font rather
        // than jumping to a later overridden run. Re-export stays idempotent because
        // `run_font_override` suppresses any run font equal to `t.font_color.font`.
        let base_font = &t.font_color.font;
        if *base_font != rpt_model::Font::default() {
            for p in &mut t.paragraphs {
                if p.runs.iter().any(|r| r.font.is_some()) {
                    for r in &mut p.runs {
                        if r.font.is_none() {
                            r.font = Some(base_font.clone());
                        }
                    }
                }
            }
        }
    }

    Ok(t)
}

/// Try to apply one field-format child node (`numeric`, `date`, `string`, …) to `field_fmt`.
/// Returns `Ok(true)` if handled, `Ok(false)` if `child` is a different node kind.
fn try_parse_field_format_child(
    child: &KdlNode,
    field_fmt: &mut FieldFormat,
) -> Result<bool, Error> {
    match child.name().value() {
        "numeric" => field_fmt.numeric = format::parse_numeric_node(child)?,
        "currency-numeric" => field_fmt.currency_numeric = format::parse_numeric_node(child)?,
        "date" => field_fmt.date = format::parse_date_node(child)?,
        "time" => field_fmt.time = format::parse_time_node(child)?,
        "date-time" => field_fmt.date_time = format::parse_date_time_node(child)?,
        "string" => field_fmt.string = format::parse_string_node(child)?,
        "boolean" => field_fmt.boolean = format::parse_boolean_node(child)?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_paragraph(node: &KdlNode) -> Result<Paragraph, Error> {
    let horizontal_alignment = match prop(node, "align") {
        Some(v) => enums::alignment(node, "align", v)?,
        None => Alignment::default(),
    };
    let indent = format::parse_indent_props(node)?;
    let mut runs = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "run" => {
                let text = opt_str_arg(child, 0)?.unwrap_or("").to_string();
                let field_ref = opt_str_prop(child, "ref")?.map(str::to_string);
                let character_spacing = twips_prop_or_zero(child, "char-spacing")?;
                let suppress_if_duplicated = flag(child, "suppress-if-duplicated")?;
                let use_system_defaults = flag(child, "use-system-defaults")?;
                let mut has_format = suppress_if_duplicated || use_system_defaults;
                let mut field_fmt = FieldFormat {
                    common: CommonFieldFormat {
                        suppress_if_duplicated,
                        use_system_defaults,
                    },
                    ..Default::default()
                };
                let mut font = None;
                for rc in children(child) {
                    if rc.name().value() == "font" {
                        font = Some(format::parse_font_node(rc)?.font);
                    } else if try_parse_field_format_child(rc, &mut field_fmt)? {
                        has_format = true;
                    } else {
                        return Err(Error::UnexpectedNode {
                            found: rc.name().value().to_string(),
                            context: "run".to_string(),
                        });
                    }
                }
                runs.push(TextRun {
                    text,
                    font,
                    field_ref,
                    character_spacing,
                    format: has_format.then_some(field_fmt),
                });
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "paragraph".to_string(),
                });
            }
        }
    }
    Ok(Paragraph {
        runs,
        indent,
        horizontal_alignment,
    })
}

fn parse_field_heading(node: &KdlNode, rest: &[&KdlNode]) -> Result<FieldHeadingObject, Error> {
    let mut h = FieldHeadingObject {
        field_object_name: str_prop_or_empty(node, "for")?,
        text: str_prop_or_empty(node, "text")?,
        max_lines: opt_int_prop::<i32>(node, "max-lines", "i32")?.unwrap_or(0),
        ..Default::default()
    };
    if let Some(v) = prop(node, "reading-order") {
        h.reading_order = enums::reading_order(node, "reading-order", v)?;
    }
    for child in rest {
        match child.name().value() {
            "font" => h.font_color = format::parse_font_node(child)?,
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "field-heading".to_string(),
                });
            }
        }
    }
    Ok(h)
}

fn parse_picture(
    node: &KdlNode,
    asset_prefix: &str,
    resolver: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<PictureObject, Error> {
    let mut p = PictureObject::default();
    if let Some(v) = prop(node, "picture-type") {
        p.picture_type = enums::picture_type(node, "picture-type", v)?;
    }
    p.crop_top = opt_twips_prop(node, "crop-top")?.unwrap_or(Twips(0));
    p.crop_bottom = opt_twips_prop(node, "crop-bottom")?.unwrap_or(Twips(0));
    p.crop_left = opt_twips_prop(node, "crop-left")?.unwrap_or(Twips(0));
    p.crop_right = opt_twips_prop(node, "crop-right")?.unwrap_or(Twips(0));
    p.ole_ordinal = opt_int_prop::<u32>(node, "ole-ordinal", "u32")?;
    p.location_formula = opt_str_prop(node, "location-formula")?.map(|s| Formula(s.to_string()));

    if let Some(source) = opt_str_prop(node, "source")? {
        crate::assets::validate_asset_source(source, "picture", "source")?;
        let full_path = format!("{asset_prefix}{source}");
        if let Some(bytes) = resolver(&full_path) {
            p.data = bytes;
        }
    }
    Ok(p)
}

fn parse_subreport_object(node: &KdlNode, rest: &[&KdlNode]) -> Result<SubreportObject, Error> {
    let mut s = SubreportObject {
        subreport_name: str_prop_or_empty(node, "target")?,
        on_demand: flag(node, "on-demand")?,
        is_imported: flag(node, "imported")?,
        ..Default::default()
    };
    for child in rest {
        match child.name().value() {
            "link" => {
                s.links.push(SubreportLink {
                    main_report_field: str_prop_or_empty(child, "main")?,
                    subreport_field: str_prop_or_empty(child, "sub")?,
                    linked_parameter: opt_str_prop(child, "param")?.map(str::to_string),
                });
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "subreport-object".to_string(),
                });
            }
        }
    }
    Ok(s)
}

struct ParsedChartAxis {
    min: f64,
    max: f64,
    number_format: ChartNumberFormat,
    auto_range: bool,
    auto_scale: bool,
    division_method: ChartDivisionMethod,
    divisions: u32,
}

fn parse_chart_axis(node: &KdlNode) -> Result<ParsedChartAxis, Error> {
    let min = opt_f64_prop(node, "min")?.unwrap_or(0.0);
    let max = opt_f64_prop(node, "max")?.unwrap_or(0.0);
    let number_format = match prop(node, "format") {
        Some(v) => enums::chart_number_format(node, "format", v)?,
        None => ChartNumberFormat::default(),
    };
    let auto_range = flag(node, "auto-range")?;
    let auto_scale = flag(node, "auto-scale")?;
    let division_method = match prop(node, "division-method") {
        Some(v) => enums::chart_division_method(node, "division-method", v)?,
        None => ChartDivisionMethod::default(),
    };
    let divisions = opt_int_prop::<u32>(node, "divisions", "u32")?.unwrap_or(0);
    Ok(ParsedChartAxis {
        min,
        max,
        number_format,
        auto_range,
        auto_scale,
        division_method,
        divisions,
    })
}

fn parse_chart_element_fonts(node: &KdlNode) -> Result<Vec<ChartElementFont>, Error> {
    let mut out: Vec<ChartElementFont> = Vec::new();
    for child in children(node) {
        let name_tok = child.name().value();
        let (idx, font_name) =
            if let Some(slot_idx) = CHART_ELEMENT_FONT_SLOTS.iter().position(|s| *s == name_tok) {
                (slot_idx, opt_str_arg(child, 0)?.unwrap_or("").to_string())
            } else if name_tok == "slot" {
                let idx_val = req_val_arg(child, 0, "element font slot index")?;
                let idx = val_to_int::<usize>(child, "arg #0", idx_val, "usize")?;
                (idx, opt_str_arg(child, 1)?.unwrap_or("").to_string())
            } else {
                return Err(Error::UnexpectedNode {
                    found: name_tok.to_string(),
                    context: "element-fonts".to_string(),
                });
            };
        if out.len() <= idx {
            out.resize_with(idx + 1, ChartElementFont::default);
        }
        out[idx] = ChartElementFont {
            name: font_name,
            is_default: flag(child, "default")?,
            weight: opt_int_prop::<u16>(child, "weight", "u16")?.unwrap_or(0),
            italic: flag(child, "italic")?,
        };
    }
    Ok(out)
}

fn parse_chart(node: &KdlNode, rest: &[&KdlNode]) -> Result<ChartObject, Error> {
    let mut def = ChartDefinition::default();
    if let Some(v) = prop(node, "layout-type") {
        def.layout_type = enums::chart_layout_type(node, "layout-type", v)?;
    }
    if let Some(v) = prop(node, "graph-type") {
        def.graph_type = enums::chart_graph_type(node, "graph-type", v)?;
    }
    def.graph_subtype = opt_int_prop::<i32>(node, "subtype", "i32")?.unwrap_or(0);
    def.title = str_prop_or_empty(node, "title")?;
    def.subtitle = str_prop_or_empty(node, "subtitle")?;
    def.footnote = str_prop_or_empty(node, "footnote")?;
    def.group_axis_title = str_prop_or_empty(node, "group-axis-title")?;
    def.data_axis_title = str_prop_or_empty(node, "data-axis-title")?;
    def.data_label = str_prop_or_empty(node, "data-label")?;
    def.legend_visible = flag(node, "legend")?;
    if let Some(v) = prop(node, "legend-position") {
        def.legend_position = enums::chart_legend_position(node, "legend-position", v)?;
    }
    def.is_vertical_bar = flag(node, "vertical-bar")?;
    if let Some(v) = prop(node, "bar-size") {
        def.bar_size = enums::chart_bar_size(node, "bar-size", v)?;
    }
    if let Some(v) = prop(node, "pie-size") {
        def.pie_size = enums::chart_pie_size(node, "pie-size", v)?;
    }
    if let Some(v) = prop(node, "slice-detachment") {
        def.slice_detachment = enums::chart_slice_detachment(node, "slice-detachment", v)?;
    }
    if let Some(v) = prop(node, "marker-size") {
        def.marker_size = enums::chart_marker_size(node, "marker-size", v)?;
    }
    if let Some(v) = prop(node, "marker-shape") {
        def.marker_shape = enums::chart_marker_shape(node, "marker-shape", v)?;
    }
    if let Some(v) = prop(node, "color-mode") {
        def.chart_color = enums::chart_color_mode(node, "color-mode", v)?;
    }
    if let Some(v) = prop(node, "data-point") {
        def.data_point = enums::chart_data_point(node, "data-point", v)?;
    }
    if let Some(v) = prop(node, "data-value-format") {
        def.data_value_number_format = enums::chart_number_format(node, "data-value-format", v)?;
    }
    if let Some(v) = prop(node, "legend-layout") {
        def.legend_layout = enums::chart_legend_layout(node, "legend-layout", v)?;
    }
    if let Some(v) = prop(node, "group-gridlines") {
        def.group_axis_gridlines = enums::chart_grid_type(node, "group-gridlines", v)?;
    }
    if let Some(v) = prop(node, "series-gridlines") {
        def.series_axis_gridlines = enums::chart_grid_type(node, "series-gridlines", v)?;
    }
    if let Some(v) = prop(node, "value-gridlines") {
        def.value_axis_gridlines = enums::chart_grid_type(node, "value-gridlines", v)?;
    }
    if let Some(v) = prop(node, "value2-gridlines") {
        def.value_axis2_gridlines = enums::chart_grid_type(node, "value2-gridlines", v)?;
    }
    def.data_labels_show_value = flag(node, "show-data-labels")?;
    if let Some(v) = prop(node, "view-angle") {
        def.view_angle = enums::chart_view_angle(node, "view-angle", v)?;
    }
    if let Some(v) = prop(node, "category-period") {
        def.category_period = Some(enums::chart_category_period(node, "category-period", v)?);
    }

    let mut data_refs = Vec::new();
    let mut category_refs = Vec::new();
    for child in rest {
        match child.name().value() {
            "data" => data_refs.push(req_str_arg(child, 0, "chart data ref")?.to_string()),
            "category" => {
                category_refs.push(req_str_arg(child, 0, "chart category ref")?.to_string());
            }
            "def-data" => def
                .data_refs
                .push(req_str_arg(child, 0, "chart definition data ref")?.to_string()),
            "def-category" => def
                .category_refs
                .push(req_str_arg(child, 0, "chart definition category ref")?.to_string()),
            "series-color" => {
                let val = req_val_arg(child, 0, "series color")?;
                def.series_colors
                    .push(crate::parse_util::parse_color_value(child, "arg #0", val)?);
            }
            "value-axis" => {
                let ax = parse_chart_axis(child)?;
                def.value_axis_min = ax.min;
                def.value_axis_max = ax.max;
                def.value_axis_number_format = ax.number_format;
                def.value_axis_auto_range = ax.auto_range;
                def.value_axis_auto_scale = ax.auto_scale;
                def.value_axis_division_method = ax.division_method;
                def.value_axis_divisions = ax.divisions;
            }
            "value2-axis" => {
                let ax = parse_chart_axis(child)?;
                def.value_axis2_min = ax.min;
                def.value_axis2_max = ax.max;
                def.value_axis2_number_format = ax.number_format;
                def.value_axis2_auto_range = ax.auto_range;
                def.value_axis2_auto_scale = ax.auto_scale;
                def.value_axis2_division_method = ax.division_method;
                def.value_axis2_divisions = ax.divisions;
            }
            "series-axis" => {
                let ax = parse_chart_axis(child)?;
                def.series_axis_min = ax.min;
                def.series_axis_max = ax.max;
                def.series_axis_number_format = ax.number_format;
                def.series_axis_auto_range = ax.auto_range;
                def.series_axis_auto_scale = ax.auto_scale;
                def.series_axis_division_method = ax.division_method;
                def.series_axis_divisions = ax.divisions;
            }
            "element-fonts" => {
                def.element_fonts = parse_chart_element_fonts(child)?;
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "chart".to_string(),
                });
            }
        }
    }

    Ok(ChartObject {
        data_refs,
        category_refs,
        definition: def,
    })
}

fn parse_map(node: &KdlNode, rest: &[&KdlNode]) -> Result<MapObject, Error> {
    let mut m = MapObject {
        geographic_field: str_prop_or_empty(node, "geographic-field")?,
        title: str_prop_or_empty(node, "title")?,
        ..Default::default()
    };
    if let Some(v) = prop(node, "layout-type") {
        m.layout_type = enums::chart_layout_type(node, "layout-type", v)?;
    }
    for child in rest {
        match child.name().value() {
            "data" => m
                .data_refs
                .push(req_str_arg(child, 0, "map data ref")?.to_string()),
            "category" => {
                m.category_refs
                    .push(req_str_arg(child, 0, "map category ref")?.to_string());
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "map".to_string(),
                });
            }
        }
    }
    Ok(m)
}

fn parse_crosstab_options(node: &KdlNode) -> Result<CrossTabGridOptions, Error> {
    Ok(CrossTabGridOptions {
        show_grid: flag(node, "show-grid")?,
        show_cell_margins: flag(node, "show-cell-margins")?,
        keep_columns_together: flag(node, "keep-columns-together")?,
        repeat_row_labels: flag(node, "repeat-row-labels")?,
        suppress_empty_rows: flag(node, "suppress-empty-rows")?,
        suppress_empty_columns: flag(node, "suppress-empty-columns")?,
        suppress_row_grand_totals: flag(node, "suppress-row-grand-totals")?,
        suppress_column_grand_totals: flag(node, "suppress-column-grand-totals")?,
        row_grand_total_color: opt_color_prop(node, "row-grand-total-color")?,
        column_grand_total_color: opt_color_prop(node, "column-grand-total-color")?,
    })
}

fn parse_crosstab_grid_format(node: &KdlNode) -> Result<CrossTabGridFormat, Error> {
    let cell_count = opt_int_prop::<u16>(node, "cell-count", "u16")?.unwrap_or(0);
    let cells_len = opt_int_prop::<usize>(node, "cells-len", "usize")?
        .unwrap_or_else(|| usize::from(cell_count));
    let style = parse_crosstab_options(node)?;
    let mut cells = vec![CrossTabCellFormat::default(); cells_len];
    for child in children(node) {
        match child.name().value() {
            "cell" => {
                let idx_val = req_val_arg(child, 0, "grid cell index")?;
                let idx = val_to_int::<usize>(child, "arg #0", idx_val, "usize")?;
                if cells.len() <= idx {
                    cells.resize_with(idx + 1, CrossTabCellFormat::default);
                }
                cells[idx] = CrossTabCellFormat {
                    flags: opt_int_prop::<u32>(child, "flags", "u32")?.unwrap_or(0),
                    background_color: opt_color_prop(child, "background")?,
                    enabled: flag(child, "enabled")?,
                };
            }
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "grid-format".to_string(),
                });
            }
        }
    }
    Ok(CrossTabGridFormat {
        cell_count,
        style,
        cells,
    })
}

fn parse_crosstab(node: &KdlNode, rest: &[&KdlNode]) -> Result<CrossTabObject, Error> {
    let options = parse_crosstab_options(node)?;
    let column_level_count = opt_int_prop::<u16>(node, "column-level-count", "u16")?.unwrap_or(0);
    let row_level_count = opt_int_prop::<u16>(node, "row-level-count", "u16")?.unwrap_or(0);

    let mut rows = Vec::new();
    let mut columns = Vec::new();
    let mut grid_format = CrossTabGridFormat::default();
    for child in rest {
        match child.name().value() {
            "row" => rows.push(parse_crosstab_dim(child)?),
            "column" => columns.push(parse_crosstab_dim(child)?),
            "grid-format" => grid_format = parse_crosstab_grid_format(child)?,
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "crosstab".to_string(),
                });
            }
        }
    }

    // Reconstruct the combined `dimensions` and `field_refs` views from `columns` + `rows`.
    let mut dimensions = Vec::with_capacity(columns.len() + rows.len());
    dimensions.extend(columns.iter().cloned());
    dimensions.extend(rows.iter().cloned());
    let field_refs = dimensions
        .iter()
        .filter(|d| !d.field_ref.is_empty())
        .map(|d| d.field_ref.clone())
        .collect();

    Ok(CrossTabObject {
        field_refs,
        dimensions,
        columns,
        rows,
        grid_format,
        column_level_count,
        row_level_count,
        options,
    })
}

fn parse_crosstab_dim(node: &KdlNode) -> Result<CrossTabDimension, Error> {
    let period = match opt_str_prop(node, "period")? {
        Some(tok) => Some(
            GroupCondition::from_token(tok).ok_or_else(|| Error::UnknownEnum {
                node: node.name().value().to_string(),
                key: "period".to_string(),
                enum_name: "GroupCondition",
                value: tok.to_string(),
            })?,
        ),
        None => None,
    };
    Ok(CrossTabDimension {
        field_ref: req_str_arg(node, 0, "dimension field ref")?.to_string(),
        suppress_subtotal: flag(node, "suppress-subtotal")?,
        suppress_label: flag(node, "suppress-label")?,
        period,
    })
}

fn parse_raw_kind(node: &KdlNode) -> Result<ReportObjectKind, Error> {
    let Some(val) = prop(node, "kind") else {
        return Ok(ReportObjectKind::Unknown);
    };
    match val {
        KdlValue::String(s) => match s.as_str() {
            "olap-grid" => Ok(ReportObjectKind::OlapGrid),
            "flash" => Ok(ReportObjectKind::Flash),
            "unknown" => Ok(ReportObjectKind::Unknown),
            other => Err(Error::UnknownEnum {
                node: "raw".to_string(),
                key: "kind".to_string(),
                enum_name: "ReportObjectKind",
                value: other.to_string(),
            }),
        },
        KdlValue::Integer(_) => Ok(ReportObjectKind::Deferred(val_to_int::<u16>(
            node, "kind", val, "u16",
        )?)),
        other => Err(Error::InvalidValue {
            node: "raw".to_string(),
            key: "kind".to_string(),
            expected: "kind token or integer",
            found: other.to_string(),
        }),
    }
}

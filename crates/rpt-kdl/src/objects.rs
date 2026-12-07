//! Report object → KDL node mapping (every [`ReportObjectKind`] variant).
//!
//! Each object becomes one node named after its kind, with the object name as the first argument,
//! its bounds as geometry properties, the kind-specific data, and finally the shared
//! [`ObjectFormat`]/border surface applied uniformly by [`apply_common`]. Every object struct is
//! destructured without `..` so a new model field fails to compile until it is emitted or skipped.

use kdl::KdlValue;
use rpt_model::{
    Alignment, Border, BoxShape, ChartBarSize, ChartColorMode, ChartDataPoint, ChartDefinition,
    ChartDivisionMethod, ChartElementFont, ChartGraphType, ChartGridType, ChartLegendLayout,
    ChartLegendPosition, ChartMarkerShape, ChartMarkerSize, ChartNumberFormat, ChartObject,
    ChartPieSize, ChartSliceDetachment, CommonFieldFormat, CrossTabCellFormat, CrossTabDimension,
    CrossTabGridFormat, CrossTabGridOptions, CrossTabObject, DrawingShape, FieldFormat,
    FieldHeadingObject, FieldObject, FieldRefKind, FieldValueType, Hyperlink,
    IndentAndSpacingFormat, LineShape, MapObject, ObjectFormat, Paragraph, PictureObject,
    ReadingOrder, Rect, ReportObject, ReportObjectKind, SubreportObject, TextObject,
    TextRotationAngle, Twips, VerticalAlignment,
};

use crate::build::{color, int, twips, Node};
use crate::enums;
use crate::format;

/// Map one report object to its KDL node.
pub(crate) fn object_node(obj: &ReportObject) -> Node {
    let ReportObject {
        name,
        bounds,
        border,
        format,
        kind,
        // A back-reference to the record this object was decoded from.
        origin: _,
    } = obj;
    let base = match kind {
        ReportObjectKind::Field(f) => field_node(name, bounds, f),
        ReportObjectKind::Text(t) => text_node(name, bounds, t),
        ReportObjectKind::FieldHeading(h) => field_heading_node(name, bounds, h),
        ReportObjectKind::Line(l) => line_node(name, bounds, l),
        ReportObjectKind::Box(b) => box_node(name, bounds, b),
        ReportObjectKind::Picture(p) => picture_node(name, bounds, p),
        ReportObjectKind::Subreport(s) => subreport_object_node(name, bounds, s),
        ReportObjectKind::BlobField(bf) => xywh(Node::new("blob-field").arg(name.as_str()), bounds)
            .prop("src", bf.data_source.as_str()),
        ReportObjectKind::Chart(c) => chart_node(name, bounds, c),
        ReportObjectKind::CrossTab(ct) => crosstab_node(name, bounds, ct),
        ReportObjectKind::OlapGrid => marker_node(name, bounds, "olap-grid"),
        ReportObjectKind::Map(m) => map_node(name, bounds, m),
        ReportObjectKind::Flash => marker_node(name, bounds, "flash"),
        ReportObjectKind::Deferred(code) => {
            xywh(Node::new("raw").arg(name.as_str()), bounds).prop("kind", int(*code))
        }
        ReportObjectKind::Unknown => marker_node(name, bounds, "unknown"),
    };
    apply_common(base, border, format)
}

/// Append `x=`/`y=`/`w=`/`h=` bounds geometry (raw twips).
fn xywh(n: Node, r: &Rect) -> Node {
    n.prop("x", twips(r.left))
        .prop("y", twips(r.top))
        .prop("w", twips(r.width))
        .prop("h", twips(r.height))
}

/// A `raw`-node placeholder for a typed-but-unproduced marker object kind.
fn marker_node(name: &str, bounds: &Rect, kind: &str) -> Node {
    xywh(Node::new("raw").arg(name), bounds).prop("kind", kind)
}

fn field_node(name: &str, bounds: &Rect, f: &FieldObject) -> Node {
    let FieldObject {
        data_source,
        ref_kind,
        value_type,
        font_color,
        format,
        summary_code,
        highlights,
    } = f;
    let mut n = xywh(Node::new("field").arg(name), bounds)
        .prop("src", data_source.as_str())
        .prop_if(
            *ref_kind != FieldRefKind::default(),
            "kind",
            enums::field_ref_kind(*ref_kind),
        )
        .prop_if(
            *value_type != FieldValueType::default(),
            "value-type",
            enums::field_value_type(*value_type),
        )
        .prop_if(
            summary_code.is_some(),
            "summary-code",
            int(summary_code.unwrap_or(0)),
        );
    if let Some(fmt) = format {
        let CommonFieldFormat {
            suppress_if_duplicated,
            use_system_defaults,
        } = &fmt.common;
        n = n
            .flag("suppress-if-duplicated", *suppress_if_duplicated)
            .flag("use-system-defaults", *use_system_defaults)
            .children(format::field_format_nodes(fmt));
    }
    n = n
        .child_opt(format::font_node(font_color))
        .children(highlights.iter().map(highlight_node));
    n
}

/// One Highlighting Expert rule (`0x00bf`) as a `highlight` child of its field node.
fn highlight_node(h: &rpt_model::HighlightCondition) -> Node {
    let rpt_model::HighlightCondition {
        operator,
        value1,
        value2,
        font_color,
        background_color,
        border_style,
    } = h;
    Node::new("highlight")
        .arg(enums::highlight_operator(*operator))
        .str_if("value", value1)
        .str_if("value2", value2)
        .prop_if(
            font_color.is_some(),
            "font-color",
            color(font_color.unwrap_or_default()),
        )
        .prop_if(
            background_color.is_some(),
            "background-color",
            color(background_color.unwrap_or_default()),
        )
        .prop_if(
            *border_style != rpt_model::LineStyle::NoLine,
            "border-style",
            enums::line_style(*border_style),
        )
}

fn text_node(name: &str, bounds: &Rect, t: &TextObject) -> Node {
    let TextObject {
        // The last literal run, superseded by the flattened `display`.
        text: _,
        max_lines,
        font_color,
        reading_order,
        // The embedded field references, already present in `paragraphs` / `display`.
        embedded_fields: _,
        display,
        paragraphs,
    } = t;
    let mut n = xywh(Node::new("text").arg(name), bounds)
        .str_if("content", display)
        .prop_if(*max_lines != 0, "max-lines", int(*max_lines))
        .prop_if(
            *reading_order != ReadingOrder::default(),
            "reading-order",
            enums::reading_order(*reading_order),
        )
        .child_opt(format::font_node(font_color));
    // The flattened `content` is enough unless a run carries its own reference or a font that differs
    // from the object's base font.
    let base = &font_color.font;
    if paragraphs.iter().any(|p| paragraph_has_detail(p, base)) {
        n = n.children(paragraphs.iter().map(|p| paragraph_node(p, base)));
    }
    n
}

fn run_font_override<'a>(
    r: &'a rpt_model::TextRun,
    base: &rpt_model::Font,
) -> Option<&'a rpt_model::Font> {
    r.font.as_ref().filter(|f| *f != base)
}

fn paragraph_has_detail(p: &Paragraph, base: &rpt_model::Font) -> bool {
    p.horizontal_alignment != Alignment::default()
        || p.indent != IndentAndSpacingFormat::default()
        || p.runs.iter().any(|r| {
            r.field_ref.is_some()
                || run_font_override(r, base).is_some()
                || r.character_spacing != Twips(0)
                || r.format
                    .as_ref()
                    .is_some_and(|f| *f != FieldFormat::default())
        })
}

fn paragraph_node(p: &Paragraph, base: &rpt_model::Font) -> Node {
    let Paragraph {
        runs,
        indent,
        horizontal_alignment,
    } = p;
    let n = Node::new("paragraph").prop_if(
        *horizontal_alignment != Alignment::default(),
        "align",
        enums::alignment(*horizontal_alignment),
    );
    let n = format::apply_indent_props(n, indent);
    n.children(runs.iter().map(|r| {
        let mut run = Node::new("run").arg(r.text.as_str());
        if let Some(reference) = &r.field_ref {
            run = run.prop("ref", reference.as_str());
        }
        run = run.prop_if(
            r.character_spacing != Twips(0),
            "char-spacing",
            twips(r.character_spacing),
        );
        if let Some(fmt) = &r.format {
            if *fmt != FieldFormat::default() {
                let CommonFieldFormat {
                    suppress_if_duplicated,
                    use_system_defaults,
                } = &fmt.common;
                run = run
                    .flag("suppress-if-duplicated", *suppress_if_duplicated)
                    .flag("use-system-defaults", *use_system_defaults)
                    .children(format::field_format_nodes(fmt));
            }
        }
        if let Some(font) = run_font_override(r, base) {
            run = run.child_opt(format::font_node(&rpt_model::FontColor {
                font: font.clone(),
                ..Default::default()
            }));
        }
        run
    }))
}

fn field_heading_node(name: &str, bounds: &Rect, h: &FieldHeadingObject) -> Node {
    let FieldHeadingObject {
        field_object_name,
        text,
        max_lines,
        font_color,
        reading_order,
    } = h;
    xywh(Node::new("field-heading").arg(name), bounds)
        .prop("for", field_object_name.as_str())
        .str_if("text", text)
        .prop_if(*max_lines != 0, "max-lines", int(*max_lines))
        .prop_if(
            *reading_order != ReadingOrder::default(),
            "reading-order",
            enums::reading_order(*reading_order),
        )
        .child_opt(format::font_node(font_color))
}

/// Append a [`DrawingShape`]'s end-point geometry and stroke, shared by line and box.
/// Emits `w=` / `h=` sparsely only when `bounds.width` / `bounds.height` diverges from
/// `(right - left)` / `(bottom - top)` (for example, lines/boxes whose end coordinate is relative
/// to a later section).
fn apply_drawing_shape(n: Node, bounds: &Rect, s: &DrawingShape) -> Node {
    let DrawingShape {
        right,
        bottom,
        line_thickness,
        extend_to_bottom_of_section,
        end_section_index,
    } = s;
    let derived_w = right.0.saturating_sub(bounds.left.0);
    let derived_h = bottom.0.saturating_sub(bounds.top.0);
    n.prop("x2", twips(*right))
        .prop("y2", twips(*bottom))
        .prop_if(bounds.width.0 != derived_w, "w", twips(bounds.width))
        .prop_if(bounds.height.0 != derived_h, "h", twips(bounds.height))
        .prop_if(
            *end_section_index != 0,
            "end-section-index",
            int(i64::from(*end_section_index)),
        )
        .prop_if(line_thickness.0 != 0, "thickness", twips(*line_thickness))
        .flag("extend-to-bottom", *extend_to_bottom_of_section)
}

fn line_node(name: &str, bounds: &Rect, l: &LineShape) -> Node {
    let LineShape { shape } = l;
    let n = Node::new("line")
        .arg(name)
        .prop("x", twips(bounds.left))
        .prop("y", twips(bounds.top));
    apply_drawing_shape(n, bounds, shape)
}

fn box_node(name: &str, bounds: &Rect, b: &BoxShape) -> Node {
    let BoxShape {
        shape,
        corner_ellipse_width,
        corner_ellipse_height,
    } = b;
    let n = Node::new("box")
        .arg(name)
        .prop("x", twips(bounds.left))
        .prop("y", twips(bounds.top));
    apply_drawing_shape(n, bounds, shape)
        .prop_if(
            corner_ellipse_width.0 != 0,
            "corner-width",
            twips(*corner_ellipse_width),
        )
        .prop_if(
            corner_ellipse_height.0 != 0,
            "corner-height",
            twips(*corner_ellipse_height),
        )
}

fn picture_node(name: &str, bounds: &Rect, p: &PictureObject) -> Node {
    let PictureObject {
        picture_type,
        // The binary payload never enters the KDL: `source` references a sidecar file (see `assets`).
        data,
        ole_ordinal,
        location_formula,
        crop_top,
        crop_bottom,
        crop_left,
        crop_right,
    } = p;
    let mut n = xywh(Node::new("picture").arg(name), bounds)
        .prop_if(
            *picture_type != rpt_model::PictureType::default(),
            "picture-type",
            enums::picture_type(*picture_type),
        )
        .prop_if(crop_top.0 != 0, "crop-top", twips(*crop_top))
        .prop_if(crop_bottom.0 != 0, "crop-bottom", twips(*crop_bottom))
        .prop_if(crop_left.0 != 0, "crop-left", twips(*crop_left))
        .prop_if(crop_right.0 != 0, "crop-right", twips(*crop_right));
    if let Some(reference) = crate::assets::picture_reference(p, name) {
        n = n
            .prop("source", reference)
            .prop("bytes", int(data.len() as i64));
    }
    if let Some(ord) = ole_ordinal {
        n = n.prop("ole-ordinal", int(*ord as i64));
    }
    if let Some(f) = location_formula {
        n = n.prop("location-formula", f.0.as_str());
    }
    n
}

fn subreport_object_node(name: &str, bounds: &Rect, s: &SubreportObject) -> Node {
    let SubreportObject {
        subreport_name,
        on_demand,
        is_imported,
        // `enable_reimport` is unpinned (always false); the reimport policy is not a KDL surface.
        enable_reimport: _,
        // Internal `Subdocument N` storage ordinal; the subreport is referenced by name.
        subdoc_index: _,
        links,
    } = s;
    xywh(Node::new("subreport-object").arg(name), bounds)
        .prop("target", subreport_name.as_str())
        .flag("on-demand", *on_demand)
        .flag("imported", *is_imported)
        .children(links.iter().map(|l| {
            Node::new("link")
                .prop("main", l.main_report_field.as_str())
                .prop("sub", l.subreport_field.as_str())
                .opt_str("param", l.linked_parameter.as_deref())
        }))
}

/// Fixed slot names for [`ChartDefinition::element_fonts`] indices `0..10`.
pub(crate) const CHART_ELEMENT_FONT_SLOTS: [&str; 10] = [
    "title",
    "subtitle",
    "footnote",
    "group-title",
    "data-title",
    "series-title",
    "legend",
    "group-label",
    "data-label",
    "series-label",
];

/// Per-axis scale/division configuration passed to [`chart_axis_node`].
struct ChartAxisSpec {
    name: &'static str,
    min: f64,
    max: f64,
    number_format: ChartNumberFormat,
    auto_range: bool,
    auto_scale: bool,
    division_method: ChartDivisionMethod,
    divisions: u32,
}

/// Emit a sparse axis-scale child node (`value-axis`, `value2-axis`, or `series-axis`) when any
/// setting on that axis deviates from its default.
fn chart_axis_node(ax: ChartAxisSpec) -> Option<Node> {
    let emit_min = ax.min.is_finite() && ax.min != 0.0;
    let emit_max = ax.max.is_finite() && ax.max != 0.0;
    if !emit_min
        && !emit_max
        && ax.number_format == ChartNumberFormat::default()
        && !ax.auto_range
        && !ax.auto_scale
        && ax.division_method == ChartDivisionMethod::default()
        && ax.divisions == 0
    {
        return None;
    }
    Some(
        Node::new(ax.name)
            .prop_if(emit_min, "min", ax.min)
            .prop_if(emit_max, "max", ax.max)
            .prop_if(
                ax.number_format != ChartNumberFormat::default(),
                "format",
                enums::chart_number_format(ax.number_format),
            )
            .flag("auto-range", ax.auto_range)
            .flag("auto-scale", ax.auto_scale)
            .prop_if(
                ax.division_method != ChartDivisionMethod::default(),
                "division-method",
                enums::chart_division_method(ax.division_method),
            )
            .prop_if(ax.divisions != 0, "divisions", int(ax.divisions)),
    )
}

fn chart_element_fonts_node(fonts: &[ChartElementFont]) -> Option<Node> {
    if fonts.is_empty() {
        return None;
    }
    Some(
        Node::new("element-fonts").children(fonts.iter().enumerate().map(|(i, ef)| {
            let ChartElementFont {
                name,
                is_default,
                weight,
                italic,
            } = ef;
            let n = if let Some(slot) = CHART_ELEMENT_FONT_SLOTS.get(i) {
                Node::new(slot).arg_if(!name.is_empty(), name.as_str())
            } else {
                Node::new("slot")
                    .arg(int(i as i64))
                    .arg_if(!name.is_empty(), name.as_str())
            };
            n.flag("default", *is_default)
                .prop_if(*weight != 0, "weight", int(*weight))
                .flag("italic", *italic)
        })),
    )
}

fn chart_node(name: &str, bounds: &Rect, c: &ChartObject) -> Node {
    let ChartObject {
        data_refs,
        category_refs,
        definition,
    } = c;
    let ChartDefinition {
        layout_type,
        graph_type,
        graph_subtype,
        title,
        subtitle,
        footnote,
        group_axis_title,
        data_axis_title,
        data_label,
        category_period,
        legend_visible,
        legend_position,
        is_vertical_bar,
        bar_size,
        pie_size,
        slice_detachment,
        marker_size,
        marker_shape,
        chart_color,
        data_point,
        data_value_number_format,
        legend_layout,
        group_axis_gridlines,
        series_axis_gridlines,
        value_axis_gridlines,
        value_axis2_gridlines,
        value_axis_min,
        value_axis_max,
        value_axis2_min,
        value_axis2_max,
        series_axis_min,
        series_axis_max,
        value_axis_number_format,
        value_axis2_number_format,
        series_axis_number_format,
        value_axis_auto_range,
        value_axis2_auto_range,
        series_axis_auto_range,
        value_axis_auto_scale,
        value_axis2_auto_scale,
        series_axis_auto_scale,
        value_axis_division_method,
        value_axis2_division_method,
        series_axis_division_method,
        value_axis_divisions,
        value_axis2_divisions,
        series_axis_divisions,
        data_labels_show_value,
        series_colors,
        view_angle,
        data_refs: def_data_refs,
        category_refs: def_category_refs,
        element_fonts,
    } = definition;
    let mut n = xywh(Node::new("chart").arg(name), bounds)
        .prop_if(
            *layout_type != rpt_model::ChartLayoutType::default(),
            "layout-type",
            enums::chart_layout_type(*layout_type),
        )
        .prop_if(
            *graph_type != ChartGraphType::default(),
            "graph-type",
            enums::chart_graph_type(*graph_type),
        )
        .prop_if(*graph_subtype != 0, "subtype", int(*graph_subtype))
        .str_if("title", title)
        .str_if("subtitle", subtitle)
        .str_if("footnote", footnote)
        .str_if("group-axis-title", group_axis_title)
        .str_if("data-axis-title", data_axis_title)
        .str_if("data-label", data_label)
        .flag("legend", *legend_visible)
        .prop_if(
            *legend_position != ChartLegendPosition::default(),
            "legend-position",
            enums::chart_legend_position(*legend_position),
        )
        .flag("vertical-bar", *is_vertical_bar)
        .prop_if(
            *bar_size != ChartBarSize::default(),
            "bar-size",
            enums::chart_bar_size(*bar_size),
        )
        .prop_if(
            *pie_size != ChartPieSize::default(),
            "pie-size",
            enums::chart_pie_size(*pie_size),
        )
        .prop_if(
            *slice_detachment != ChartSliceDetachment::default(),
            "slice-detachment",
            enums::chart_slice_detachment(*slice_detachment),
        )
        .prop_if(
            *marker_size != ChartMarkerSize::default(),
            "marker-size",
            enums::chart_marker_size(*marker_size),
        )
        .prop_if(
            *marker_shape != ChartMarkerShape::default(),
            "marker-shape",
            enums::chart_marker_shape(*marker_shape),
        )
        .prop_if(
            *chart_color != ChartColorMode::default(),
            "color-mode",
            enums::chart_color_mode(*chart_color),
        )
        .prop_if(
            *data_point != ChartDataPoint::default(),
            "data-point",
            enums::chart_data_point(*data_point),
        )
        .prop_if(
            *data_value_number_format != ChartNumberFormat::default(),
            "data-value-format",
            enums::chart_number_format(*data_value_number_format),
        )
        .prop_if(
            *legend_layout != ChartLegendLayout::default(),
            "legend-layout",
            enums::chart_legend_layout(*legend_layout),
        )
        .prop_if(
            *group_axis_gridlines != ChartGridType::default(),
            "group-gridlines",
            enums::chart_grid_type(*group_axis_gridlines),
        )
        .prop_if(
            *series_axis_gridlines != ChartGridType::default(),
            "series-gridlines",
            enums::chart_grid_type(*series_axis_gridlines),
        )
        .prop_if(
            *value_axis_gridlines != ChartGridType::default(),
            "value-gridlines",
            enums::chart_grid_type(*value_axis_gridlines),
        )
        .prop_if(
            *value_axis2_gridlines != ChartGridType::default(),
            "value2-gridlines",
            enums::chart_grid_type(*value_axis2_gridlines),
        )
        .flag("show-data-labels", *data_labels_show_value)
        .prop_if(
            *view_angle != rpt_model::ChartViewAngle::default(),
            "view-angle",
            enums::chart_view_angle(*view_angle),
        );
    if let Some(period) = category_period {
        n = n.prop("category-period", enums::chart_category_period(*period));
    }
    n.children(data_refs.iter().map(|r| Node::new("data").arg(r.as_str())))
        .children(
            category_refs
                .iter()
                .map(|r| Node::new("category").arg(r.as_str())),
        )
        .children(
            def_data_refs
                .iter()
                .map(|r| Node::new("def-data").arg(r.as_str())),
        )
        .children(
            def_category_refs
                .iter()
                .map(|r| Node::new("def-category").arg(r.as_str())),
        )
        .children(
            series_colors
                .iter()
                .map(|c| Node::new("series-color").arg(color(*c))),
        )
        .child_opt(chart_axis_node(ChartAxisSpec {
            name: "value-axis",
            min: *value_axis_min,
            max: *value_axis_max,
            number_format: *value_axis_number_format,
            auto_range: *value_axis_auto_range,
            auto_scale: *value_axis_auto_scale,
            division_method: *value_axis_division_method,
            divisions: *value_axis_divisions,
        }))
        .child_opt(chart_axis_node(ChartAxisSpec {
            name: "value2-axis",
            min: *value_axis2_min,
            max: *value_axis2_max,
            number_format: *value_axis2_number_format,
            auto_range: *value_axis2_auto_range,
            auto_scale: *value_axis2_auto_scale,
            division_method: *value_axis2_division_method,
            divisions: *value_axis2_divisions,
        }))
        .child_opt(chart_axis_node(ChartAxisSpec {
            name: "series-axis",
            min: *series_axis_min,
            max: *series_axis_max,
            number_format: *series_axis_number_format,
            auto_range: *series_axis_auto_range,
            auto_scale: *series_axis_auto_scale,
            division_method: *series_axis_division_method,
            divisions: *series_axis_divisions,
        }))
        .child_opt(chart_element_fonts_node(element_fonts))
}

fn map_node(name: &str, bounds: &Rect, m: &MapObject) -> Node {
    let MapObject {
        geographic_field,
        data_refs,
        category_refs,
        layout_type,
        title,
    } = m;
    xywh(Node::new("map").arg(name), bounds)
        .prop_if(
            *layout_type != rpt_model::ChartLayoutType::default(),
            "layout-type",
            enums::chart_layout_type(*layout_type),
        )
        .str_if("geographic-field", geographic_field)
        .str_if("title", title)
        .children(data_refs.iter().map(|r| Node::new("data").arg(r.as_str())))
        .children(
            category_refs
                .iter()
                .map(|r| Node::new("category").arg(r.as_str())),
        )
}

fn apply_crosstab_options(n: Node, options: &CrossTabGridOptions) -> Node {
    let CrossTabGridOptions {
        show_grid,
        show_cell_margins,
        keep_columns_together,
        repeat_row_labels,
        suppress_empty_rows,
        suppress_empty_columns,
        suppress_row_grand_totals,
        suppress_column_grand_totals,
        row_grand_total_color,
        column_grand_total_color,
    } = options;
    let mut n = n
        .flag("show-grid", *show_grid)
        .flag("show-cell-margins", *show_cell_margins)
        .flag("keep-columns-together", *keep_columns_together)
        .flag("repeat-row-labels", *repeat_row_labels)
        .flag("suppress-empty-rows", *suppress_empty_rows)
        .flag("suppress-empty-columns", *suppress_empty_columns)
        .flag("suppress-row-grand-totals", *suppress_row_grand_totals)
        .flag(
            "suppress-column-grand-totals",
            *suppress_column_grand_totals,
        );
    if let Some(c) = row_grand_total_color {
        n = n.prop("row-grand-total-color", color(*c));
    }
    if let Some(c) = column_grand_total_color {
        n = n.prop("column-grand-total-color", color(*c));
    }
    n
}

fn crosstab_grid_format_node(gf: &CrossTabGridFormat) -> Option<Node> {
    if *gf == CrossTabGridFormat::default() {
        return None;
    }
    let CrossTabGridFormat {
        cell_count,
        style,
        cells,
    } = gf;
    let n = Node::new("grid-format")
        .prop_if(*cell_count != 0, "cell-count", int(*cell_count))
        .prop_if(
            cells.len() != usize::from(*cell_count),
            "cells-len",
            int(cells.len() as i64),
        );
    let n = apply_crosstab_options(n, style);
    Some(n.children(cells.iter().enumerate().filter_map(|(i, cell)| {
        if *cell == CrossTabCellFormat::default() {
            return None;
        }
        let CrossTabCellFormat {
            flags,
            background_color,
            enabled,
        } = cell;
        let mut cn = Node::new("cell")
            .arg(int(i as i64))
            .prop_if(*flags != 0, "flags", int(*flags))
            .flag("enabled", *enabled);
        if let Some(bg) = background_color {
            cn = cn.prop("background", color(*bg));
        }
        Some(cn)
    })))
}

fn crosstab_node(name: &str, bounds: &Rect, ct: &CrossTabObject) -> Node {
    let CrossTabObject {
        // The row/column bindings, redundant with the `columns` / `rows` axis-split view below.
        field_refs: _,
        // The combined dimension list, a superset of `columns` + `rows`.
        dimensions: _,
        columns,
        rows,
        grid_format,
        column_level_count,
        row_level_count,
        options,
    } = ct;
    let n = apply_crosstab_options(xywh(Node::new("crosstab").arg(name), bounds), options)
        .prop_if(
            *column_level_count != 0,
            "column-level-count",
            int(*column_level_count),
        )
        .prop_if(
            *row_level_count != 0,
            "row-level-count",
            int(*row_level_count),
        );
    let dim = |node_name: &'static str| {
        move |d: &CrossTabDimension| {
            Node::new(node_name)
                .arg(d.field_ref.as_str())
                .flag("suppress-subtotal", d.suppress_subtotal)
                .flag("suppress-label", d.suppress_label)
                .opt_str("period", d.period.as_ref().map(|c| c.token()))
        }
    };
    // No measure children: a cross-tab's measures are the report's own summary definitions, which
    // this document already states as `summary` field definitions. Repeating them here would assert
    // an attribution the file does not record.
    n.children(
        rows.iter()
            .filter(|d| !d.field_ref.is_empty())
            .map(dim("row")),
    )
    .children(
        columns
            .iter()
            .filter(|d| !d.field_ref.is_empty())
            .map(dim("column")),
    )
    .child_opt(crosstab_grid_format_node(grid_format))
}

/// Append the shared [`ObjectFormat`] / border surface every object carries.
fn apply_common(n: Node, border: &Border, fmt: &ObjectFormat) -> Node {
    let ObjectFormat {
        suppress,
        can_grow,
        keep_together,
        close_at_page_break,
        horizontal_alignment,
        vertical_alignment,
        css_class,
        hyperlink,
        tooltip_text,
        text_rotation,
        condition_formulas,
    } = fmt;
    let mut n = n
        .flag("can-grow", *can_grow)
        .flag("keep-together", *keep_together)
        .flag("close-at-page-break", *close_at_page_break)
        .prop_if(
            *horizontal_alignment != Alignment::default(),
            "align",
            enums::alignment(*horizontal_alignment),
        )
        .prop_if(
            *vertical_alignment != VerticalAlignment::default(),
            "valign",
            enums::vertical_alignment(*vertical_alignment),
        )
        .opt_str("css-class", css_class.as_deref())
        .opt_str("tooltip", tooltip_text.as_deref());
    if let Some(rot) = rotation(*text_rotation) {
        n = n.prop("rotate", rot);
    }
    // The suppress property carries its conditional formula as an adjacent `when=` (Conditioned<T>).
    if suppress.value || suppress.formula.is_some() {
        n = n.prop("suppress", suppress.value);
        if let Some(f) = &suppress.formula {
            n = n.prop("when", f.0.as_str());
        }
    }
    if let Some(h) = hyperlink {
        let Hyperlink { text, kind } = h;
        n = n.child(
            Node::new("hyperlink")
                .arg(text.as_str())
                .prop("type", enums::hyperlink_type(*kind)),
        );
    }
    n.child_opt(format::border_node(border))
        .children(format::condition_formula_nodes(condition_formulas))
}

/// The text-rotation angle as a bare-integer degree value, or `None` when unrotated (the default).
fn rotation(r: TextRotationAngle) -> Option<KdlValue> {
    match r {
        TextRotationAngle::Rotate0 => None,
        TextRotationAngle::Rotate90 => Some(int(90)),
        TextRotationAngle::Rotate270 => Some(int(270)),
        TextRotationAngle::Other(c) => Some(int(c)),
    }
}

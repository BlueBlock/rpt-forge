use super::*;

/// A cross-tab pivots the detail rows into a grid: region (rows) × quarter (cols), Sum(amt) cells,
/// rendered as native draw-ops.
#[test]
fn crosstab_renders_a_grid_from_data() {
    use rpt_pages::{DrawOp, ObjectKind};

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["East", "Q1", "10"],
            &["West", "Q1", "20"],
            &["East", "Q2", "30"],
            &["West", "Q2", "40"],
        ],
    );
    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4200,
                vec![crosstab_object("CT1")],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(
                AreaSectionKind::Detail,
                "D",
                200,
                vec![text_object("row", "x", 0)],
            )],
        ),
    ];
    let src = SavedDataSource::new(&saved);
    let ds = build_dataset(&src, &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    // Collect the cross-tab-sourced draw-ops and their text.
    let texts: Vec<String> = doc
        .pages
        .iter()
        .flat_map(|p| &p.ops)
        .filter_map(|op| match op {
            DrawOp::Text(t)
                if t.source
                    .as_ref()
                    .is_some_and(|s| s.kind == ObjectKind::CrossTab) =>
            {
                Some(t.text.clone())
            }
            _ => None,
        })
        .collect();
    // Headers (East/West rows, Q1/Q2 cols) + the four cell sums (2-decimal formatted) must be present.
    for expected in [
        "East", "West", "Q1", "Q2", "10.00", "20.00", "30.00", "40.00",
    ] {
        assert!(
            texts.iter().any(|t| t == expected),
            "cross-tab grid missing {expected:?}: {texts:?}"
        );
    }
}

/// A cross-tab's decomposed cell objects (the decoder surfaces them flat in the section, inside the
/// cross-tab box) must not be drawn on top of the native grid; a real object outside the box still is.
#[test]
fn crosstab_decomposed_cell_objects_are_not_double_drawn() {
    let ct = crosstab_object("CT1"); // box: left 100, top 0, 8000 × 4000
    let inside = text_object("", "INSIDE_CELL", 500); // top-left (100, 500): within the cross-tab box
    let mut outside = text_object("Title", "OUTSIDE_TITLE", 0);
    outside.bounds.top = Twips(4500); // below the cross-tab box bottom (4000)

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["East", "Q1", "10"]],
    );
    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            5000,
            vec![ct, inside, outside],
        )],
    )];
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let texts: Vec<&str> = doc
        .pages
        .iter()
        .flat_map(|p| &p.ops)
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !texts.contains(&"INSIDE_CELL"),
        "a cell object inside the cross-tab box must be suppressed (drawn by the grid): {texts:?}"
    );
    assert!(
        texts.contains(&"OUTSIDE_TITLE"),
        "an object outside the cross-tab box must still render: {texts:?}"
    );
}

/// A cross-tab with Crystal's decomposed template children sizes cells from the template, honours
/// right/bottom grand-total placement, formats Currency measures, grows vertically, splits wide
/// columns onto horizontal overflow pages (honouring `repeat_row_labels`), and splits tall rows
/// across vertical pages with repeated column headers.
#[test]
fn crosstab_template_sizes_cells_and_paginates_horizontally_and_vertically() {
    use rpt_model::{
        CrossTabDimension, CrossTabObject, CurrencySymbolFormat, FieldFormat, FieldObject,
        FieldRefKind, Font, FontColor, TextObject,
    };

    // Build a 3x3 cross-tab template at (0, 0), margin=100:
    //   row_label_w = 1000 + 200 = 1200, data_col_w = 1000 + 200 = 1200, total_col_w = 1000 + 200 = 1200
    //   Total column on RIGHT (left=2500 > data_col_left=1300)
    //   Total row at BOTTOM (top=900 > data_row_top=500)
    //   row heights = 200 + 200 = 400 each.
    let mut ct = CrossTabObject::default();
    ct.options.show_grid = true;
    ct.options.show_cell_margins = true;
    ct.rows = vec![CrossTabDimension {
        field_ref: "t.region".into(),
        ..Default::default()
    }];
    ct.columns = vec![CrossTabDimension {
        field_ref: "t.cat".into(),
        ..Default::default()
    }];
    let mut ct_obj = ReportObject::default();
    ct_obj.name = "CT1".into();
    ct_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(3600),
        height: Twips(1200),
    };
    ct_obj.kind = ReportObjectKind::CrossTab(ct);

    let make_field = |l, t, w, h, ref_kind, vt, fmt: Option<FieldFormat>| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind,
            value_type: vt,
            font_color: FontColor {
                font: Font {
                    name: "Arial".into(),
                    size_pt: 10.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            format: fmt,
            ..Default::default()
        }));
        o
    };
    let make_text = |l, t, w, h| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Text(TextObject::default());
        o
    };

    let mut cur_fmt = FieldFormat::default();
    cur_fmt.common.use_system_defaults = false;
    cur_fmt.currency_numeric.currency_symbol = CurrencySymbolFormat::FloatingSymbol;
    cur_fmt.currency_numeric.currency_symbol_text = "$".into();
    cur_fmt.currency_numeric.decimal_places = 2;
    cur_fmt.currency_numeric.decimal_symbol = ".".into();
    cur_fmt.currency_numeric.thousand_symbol = ",".into();
    cur_fmt.currency_numeric.zero_value_string = "<Default Format>".into();

    let col_hdr = make_field(
        1300,
        100,
        1000,
        200,
        FieldRefKind::GroupName,
        FieldValueType::Unknown,
        None,
    );
    let gt_col_hdr = make_text(2500, 100, 1000, 200);
    let row_hdr = make_field(
        100,
        500,
        1000,
        200,
        FieldRefKind::GroupName,
        FieldValueType::Unknown,
        None,
    );
    let gt_row_hdr = make_text(100, 900, 1000, 200);
    let data_cell = make_field(
        1300,
        500,
        1000,
        200,
        FieldRefKind::Summary,
        FieldValueType::Currency,
        Some(cur_fmt),
    );

    // Narrow page (width=3800 → fits col0 [1200] + 2 data cols [2400] = 3600; 3rd col + Total spill to p2).
    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(3800);
    report.print_options.content_height = Twips(4000);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            1200,
            vec![ct_obj, col_hdr, gt_col_hdr, row_hdr, gt_row_hdr, data_cell],
        )],
    )];

    // Unsorted inputs confirm ascending sort on both axes.
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.cat", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["West", "C3", "30"],
            &["East", "C1", "10"],
            &["East", "C2", "20"],
        ],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    assert_eq!(
        doc.pages.len(),
        2,
        "wide crosstab spills onto 1 horizontal overflow page"
    );
    let page_texts = |pg: &rpt_pages::Page| -> Vec<String> {
        pg.ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    let p1 = page_texts(&doc.pages[0]);
    let p2 = page_texts(&doc.pages[1]);
    // Page 1 carries row labels (ascending: East, West, Total) + C1, C2 formatted as Currency,
    // with left-aligned unshaded headers and an open top-left corner cell (top line starts at
    // x=1200, left line starts at y=400).
    assert!(p1.contains(&"C1".to_string()) && p1.contains(&"C2".to_string()));
    assert!(
        !p1.contains(&"C3".to_string()),
        "C3 should spill to p2: {p1:?}"
    );
    assert!(
        p1.contains(&"$10.00".to_string()),
        "Currency format applied: {p1:?}"
    );
    assert!(
        doc.pages[0]
            .ops
            .iter()
            .all(|op| !matches!(op, DrawOp::Rect(_))),
        "unstyled template headers draw no default grey fills"
    );
    assert!(
        doc.pages[0].ops.iter().any(|op| matches!(
            op,
            DrawOp::Line(l) if l.from.x.0 == 1200 && l.from.y.0 == 0 && l.to.y.0 == 0
        )),
        "top border starts past open (0, 0) corner"
    );
    assert!(
        doc.pages[0].ops.iter().any(|op| matches!(
            op,
            DrawOp::Line(l) if l.from.x.0 == 0 && l.from.y.0 == 400 && l.to.x.0 == 0
        )),
        "left border starts below open (0, 0) corner"
    );
    assert!(
        doc.pages[0].ops.iter().any(|op| matches!(
            op,
            DrawOp::Text(t) if t.text == "C1" && t.align == rpt_pages::TextAlign::Left
        )),
        "column header defaults to left alignment"
    );
    // Page 2 carries C3 + right-side Total, without repeating row labels (`repeat_row_labels=false`).
    assert!(p2.contains(&"C3".to_string()) && p2.contains(&"Total".to_string()));
    assert!(
        !p2.contains(&"East".to_string()),
        "row labels omitted on overflow: {p2:?}"
    );
    assert!(
        p2.contains(&"$60.00".to_string()),
        "grand total on right/bottom: {p2:?}"
    );

    // Enabling `repeat_row_labels` repeats East/West on the horizontal overflow page.
    if let ReportObjectKind::CrossTab(ref mut ct) =
        report.report_definition.areas[0].sections[0].objects[0].kind
    {
        ct.options.repeat_row_labels = true;
    }
    let doc_rep = layout(&report, &ds, &formulas);
    let p2_rep = page_texts(&doc_rep.pages[1]);
    assert!(
        p2_rep.contains(&"East".to_string()) && p2_rep.contains(&"West".to_string()),
        "repeat_row_labels repeats row labels on overflow: {p2_rep:?}"
    );

    // Short page height (900 twips → header 400 + 1 row 400 = 800 fits per vertical page) splits
    // the 4 logical rows (hdr + East + West + Total) across 3 vertical pages (each with 2
    // horizontal strips → 6 physical pages total), repeating column headers on each vertical page.
    report.print_options.content_height = Twips(900);
    let doc_v = layout(&report, &ds, &formulas);
    assert_eq!(
        doc_v.pages.len(),
        6,
        "3 vertical pages × 2 horizontal strips"
    );
    let v2 = page_texts(&doc_v.pages[2]);
    assert!(
        v2.contains(&"C1".to_string()) && v2.contains(&"West".to_string()),
        "vertical continuation repeats column header and continues with West: {v2:?}"
    );

    // An overlong 1-line row label is clipped to the cell's inner width rather than bleeding into
    // the adjacent numeric column.
    report.print_options.content_height = Twips(4000);
    let long_saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.cat", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["Pedal Pusher Bikes Incorporated Unlimited", "C1", "10"]],
    );
    let long_ds = build_dataset(&SavedDataSource::new(&long_saved), &report.data_definition);
    let long_doc = layout(&report, &long_ds, &formulas);
    let long_texts = page_texts(&long_doc.pages[0]);
    let clipped = long_texts
        .iter()
        .find(|t| t.starts_with("Pedal"))
        .expect("clipped row label emitted");
    assert!(
        clipped.len() < "Pedal Pusher Bikes Incorporated Unlimited".len(),
        "overlong 1-line label should clip to cell width, got {clipped:?}"
    );
}

#[test]
fn crosstab_cell_conditionals_evaluate_current_field_and_grid_values() {
    use rpt_model::{Color, CrossTabDimension, CrossTabGridOptions, CrossTabObject};
    use rpt_pages::{DrawOp, Fill};

    let ct_obj = ReportObject {
        name: "CTCond".into(),
        bounds: Rect {
            left: Twips(0),
            top: Twips(0),
            width: Twips(3600),
            height: Twips(1200),
        },
        kind: ReportObjectKind::CrossTab(CrossTabObject {
            rows: vec![CrossTabDimension {
                field_ref: "t.region".into(),
                ..Default::default()
            }],
            columns: vec![CrossTabDimension {
                field_ref: "t.quarter".into(),
                ..Default::default()
            }],
            options: CrossTabGridOptions {
                show_grid: true,
                show_cell_margins: true,
                ..Default::default()
            },
            ..Default::default()
        }),
        ..Default::default()
    };

    let make_field = |left, top, width, height, ref_kind| {
        let mut f = FieldObject::default();
        f.ref_kind = ref_kind;
        ReportObject {
            bounds: Rect {
                left: Twips(left),
                top: Twips(top),
                width: Twips(width),
                height: Twips(height),
            },
            kind: ReportObjectKind::Field(Box::new(f)),
            ..Default::default()
        }
    };

    let col_hdr = make_field(1300, 100, 1000, 200, FieldRefKind::GroupName);
    let row_hdr = make_field(100, 500, 1000, 200, FieldRefKind::GroupName);
    let mut data_cell = make_field(1300, 500, 1000, 200, FieldRefKind::Summary);
    if let ReportObjectKind::Field(ref mut f) = data_cell.kind {
        f.font_color.condition_formulas.push((
            "Font_Color".into(),
            "If CurrentFieldValue >= 30 Then crRed Else crBlack".into(),
        ));
        f.font_color.condition_formulas.push((
            "Font_Style".into(),
            "If CurrentFieldValue >= 30 Then crBold Else crRegular".into(),
        ));
    }
    data_cell.border.condition_formulas.push((
        "Back_Color".into(),
        "If GridRowColumnValue(\"t.region\") = \"West\" And GridRowColumnValue(\"t.quarter\") = \"Q2\" Then crYellow Else crNoColor".into(),
    ));
    data_cell.format.condition_formulas.push((
        "Display_String".into(),
        "If CurrentFieldValue >= 40 Then \"TOP\" Else ToText(CurrentFieldValue, 0)".into(),
    ));

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(12000);
    report.print_options.content_height = Twips(6000);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            1200,
            vec![ct_obj, col_hdr, row_hdr, data_cell],
        )],
    )];

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["East", "Q1", "10"],
            &["East", "Q2", "30"],
            &["West", "Q1", "20"],
            &["West", "Q2", "40"],
        ],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let runs: Vec<&rpt_pages::TextRun> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    let red = Color {
        a: 255,
        r: 255,
        g: 0,
        b: 0,
    };
    let yellow = Color {
        a: 255,
        r: 255,
        g: 255,
        b: 0,
    };

    let top_run = runs
        .iter()
        .find(|r| r.text == "TOP")
        .expect("Display_String override for >= 40 cell");
    assert_eq!(top_run.color, red);
    assert!(top_run.font.bold);

    let thirty_run = runs
        .iter()
        .find(|r| r.text == "30")
        .expect("30 cell present");
    assert_eq!(thirty_run.color, red);
    assert!(thirty_run.font.bold);

    let ten_run = runs
        .iter()
        .find(|r| r.text == "10")
        .expect("10 cell present");
    assert_ne!(ten_run.color, red);
    assert!(!ten_run.font.bold);

    let yellow_fills = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill == Some(Fill::Solid(yellow))))
        .count();
    assert_eq!(
        yellow_fills, 1,
        "exactly West/Q2 cell should receive yellow fill"
    );
}

#[test]
fn crosstab_multilevel_grid_row_column_value_resolves_all_levels() {
    use rpt_model::{
        Color, CrossTabDimension, CrossTabObject, FieldObject, FieldRefKind, FieldValueType,
        Rect as MRect, ReportObject, ReportObjectKind,
    };
    use rpt_pages::{DrawOp, Fill};

    let make_dim = |field_ref: &str| CrossTabDimension {
        field_ref: field_ref.into(),
        ..Default::default()
    };

    let ct = CrossTabObject {
        rows: vec![make_dim("t.region"), make_dim("t.product")],
        columns: vec![make_dim("t.year"), make_dim("t.quarter")],
        options: rpt_model::CrossTabGridOptions {
            show_grid: true,
            show_cell_margins: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let ct_obj = ReportObject {
        name: "CrossTabMultiCond".into(),
        kind: ReportObjectKind::CrossTab(ct),
        bounds: MRect {
            left: Twips(0),
            top: Twips(0),
            width: Twips(7200),
            height: Twips(1200),
        },
        ..Default::default()
    };

    let make_field = |left, top, width, height, kind| ReportObject {
        kind: ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind: kind,
            ..Default::default()
        })),
        bounds: MRect {
            left: Twips(left),
            top: Twips(top),
            width: Twips(width),
            height: Twips(height),
        },
        ..Default::default()
    };

    let col_hdr = make_field(2600, 100, 1000, 200, FieldRefKind::GroupName);
    let mut row_hdr = make_field(100, 500, 1000, 200, FieldRefKind::GroupName);
    if let ReportObjectKind::Field(ref mut f) = row_hdr.kind {
        f.font_color.condition_formulas.push((
            "Font_Color".into(),
            "If GridRowColumnValue(\"t.product\") = \"Gadget\" Then crBlue Else crBlack".into(),
        ));
    }
    let mut data_cell = make_field(2600, 500, 1000, 200, FieldRefKind::Summary);
    data_cell.border.condition_formulas.push((
        "Back_Color".into(),
        "If GridRowColumnValue(\"t.region\") = \"West\" And GridRowColumnValue(\"t.product\") = \"Gadget\" And GridRowColumnValue(\"t.year\") = \"2025\" And GridRowColumnValue(\"t.quarter\") = \"Q2\" Then crYellow Else crNoColor".into(),
    ));
    data_cell.format.condition_formulas.push((
        "Display_String".into(),
        "If GridRowColumnValue(\"t.region\") = \"West\" And GridRowColumnValue(\"t.product\") = \"Gadget\" And CurrentFieldValue >= 40 Then \"HIT\" Else ToText(CurrentFieldValue, 0)".into(),
    ));

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(12000);
    report.print_options.content_height = Twips(6000);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            1800,
            vec![ct_obj, col_hdr, row_hdr, data_cell],
        )],
    )];

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.product", FieldValueType::String),
            ("t.year", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["East", "Widget", "2025", "Q1", "10"],
            &["West", "Widget", "2025", "Q2", "50"],
            &["West", "Gadget", "2025", "Q1", "20"],
            &["West", "Gadget", "2025", "Q2", "45"],
        ],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let runs: Vec<&rpt_pages::TextRun> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    let blue = Color {
        a: 255,
        r: 0,
        g: 0,
        b: 255,
    };
    let yellow = Color {
        a: 255,
        r: 255,
        g: 255,
        b: 0,
    };

    // Only West / Gadget / 2025 / Q2 (value 45) satisfies all 4 axis conditions + >= 40.
    let texts: Vec<&str> = runs.iter().map(|r| r.text.as_str()).collect();
    assert!(
        runs.iter().any(|r| r.text == "HIT"),
        "expected Display_String override 'HIT' using outer+inner GridRowColumnValue + CurrentFieldValue; got {texts:?}"
    );
    // West / Widget / 2025 / Q2 (value 50) must NOT become HIT because product != Gadget.
    assert!(
        runs.iter().any(|r| r.text == "50"),
        "expected West/Widget/2025/Q2 to stay '50'"
    );
    // Inner row header "Gadget" gets blue font from row_header_conds.
    let gadget_hdr = runs
        .iter()
        .find(|r| r.text == "Gadget")
        .expect("inner row header 'Gadget' present");
    assert_eq!(gadget_hdr.color, blue);

    let yellow_fills = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill == Some(Fill::Solid(yellow))))
        .count();
    assert_eq!(
        yellow_fills, 1,
        "exactly the West/Gadget/2025/Q2 cell should receive yellow fill"
    );
}

#[test]
fn crosstab_multilevel_axes_render_nested_headers_subtotals_and_percent_measure() {
    use rpt_model::{
        CrossTabDimension, CrossTabObject, FieldDef, FieldKindData, FieldObject, FieldRefKind,
        Font, FontColor, SummaryField, SummaryOperation, TextObject,
    };

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.city", FieldValueType::String),
            ("t.year", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["East", "Boston", "2024", "Q1", "10"],
            &["East", "New York", "2024", "Q2", "30"],
            &["West", "Seattle", "2025", "Q1", "60"],
        ],
    );

    let mut ct = CrossTabObject::default();
    ct.options.show_grid = true;
    ct.rows = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.region".into(),
            ..Default::default()
        },
        CrossTabDimension {
            field_ref: "t.city".into(),
            ..Default::default()
        },
    ];
    ct.columns = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.year".into(),
            ..Default::default()
        },
        CrossTabDimension {
            field_ref: "t.quarter".into(),
            ..Default::default()
        },
    ];

    let mut ct_obj = ReportObject::default();
    ct_obj.name = "CT_MULTI".into();
    ct_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(10000),
        height: Twips(4000),
    };
    ct_obj.kind = ReportObjectKind::CrossTab(ct);

    let pct_measure = FieldDef {
        name: "Pct of Sum".into(),
        kind: FieldKindData::Summary(SummaryField {
            operation: SummaryOperation::Sum,
            summarized_field: "t.amt".into(),
            is_percentage_summary: true,
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def(), pct_measure];
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            4200,
            vec![ct_obj.clone()],
        )],
    )];

    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let texts: Vec<String> = doc
        .pages
        .iter()
        .flat_map(|p| &p.ops)
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();

    assert_eq!(texts.iter().filter(|t| t.as_str() == "East").count(), 1);
    assert_eq!(texts.iter().filter(|t| t.as_str() == "West").count(), 1);
    assert_eq!(texts.iter().filter(|t| t.as_str() == "2024").count(), 1);
    assert_eq!(texts.iter().filter(|t| t.as_str() == "2025").count(), 1);
    for expected in [
        "Boston", "New York", "Seattle", "Q1", "Q2", "10.00", "10.00%", "30.00", "30.00%", "40.00",
        "40.00%", "60.00", "60.00%", "100.00", "100.00%",
    ] {
        assert!(
            texts.iter().any(|t| t == expected),
            "multi-level cross-tab missing {expected:?}: {texts:?}"
        );
    }

    let make_field = |l, t, w, h, ref_kind| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind,
            value_type: FieldValueType::Unknown,
            font_color: FontColor {
                font: Font {
                    name: "Arial".into(),
                    size_pt: 9.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }));
        o
    };
    let make_text = |l, t, w, h| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Text(TextObject::default());
        o
    };
    let mut tpl_ct = ct_obj;
    tpl_ct.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(4800),
        height: Twips(1600),
    };
    if let ReportObjectKind::CrossTab(ref mut c) = tpl_ct.kind {
        c.options.repeat_row_labels = true;
    }
    let col_hdr_outer = make_field(2400, 0, 1200, 300, FieldRefKind::GroupName);
    let col_hdr_inner = make_field(2400, 300, 1200, 300, FieldRefKind::GroupName);
    let gt_col_hdr = make_text(3600, 0, 1200, 300);
    let row_hdr_outer = make_field(0, 600, 1200, 400, FieldRefKind::GroupName);
    let row_hdr_inner = make_field(1200, 600, 1200, 400, FieldRefKind::GroupName);
    let gt_row_hdr = make_text(0, 1000, 1200, 400);

    report.print_options.content_width = Twips(4800);
    report.print_options.content_height = Twips(1600);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportHeader,
        vec![section(
            AreaSectionKind::ReportHeader,
            "RH",
            1600,
            vec![
                tpl_ct,
                col_hdr_outer,
                col_hdr_inner,
                gt_col_hdr,
                row_hdr_outer,
                row_hdr_inner,
                gt_row_hdr,
            ],
        )],
    )];
    let tpl_doc = layout(&report, &ds, &formulas);
    assert!(
        tpl_doc.pages.len() >= 2,
        "template-sized multi-level cross-tab should paginate across multiple pages, got {}",
        tpl_doc.pages.len()
    );
    let all_tpl_texts: Vec<String> = tpl_doc
        .pages
        .iter()
        .flat_map(|p| &p.ops)
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    for expected in ["East", "Boston", "2024", "Q1", "40.00%", "100.00%"] {
        assert!(
            all_tpl_texts.iter().any(|t| t == expected),
            "paginated multi-level cross-tab missing {expected:?}: {all_tpl_texts:?}"
        );
    }
}

/// A cross-tab placed in a group header/footer pivots only the enclosing group's rows, while one in
/// the report header still pivots the entire dataset.
#[test]
fn group_band_crosstab_scopes_to_enclosing_group_rows() {
    use rpt_pages::{DrawOp, ObjectKind};

    let saved = saved_data(
        &[
            ("t.prov", FieldValueType::String),
            ("t.region", FieldValueType::String),
            ("t.quarter", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["BC", "Vancouver", "Q1", "10"],
            &["BC", "Victoria", "Q1", "20"],
            &["ON", "Toronto", "Q1", "100"],
        ],
    );
    let mut report = Report::default();
    let mut group = rpt_model::Group::default();
    group.condition_field = "t.prov".to_string();
    report.data_definition.groups = vec![group];
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4200,
                vec![crosstab_object("CT_RH")],
            )],
        ),
        area(
            AreaSectionKind::GroupHeader,
            vec![section(
                AreaSectionKind::GroupHeader,
                "GH1",
                4200,
                vec![crosstab_object("CT_GH")],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 0, vec![])],
        ),
    ];
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let texts_for = |section_name: &str| -> Vec<String> {
        doc.pages
            .iter()
            .flat_map(|p| &p.ops)
            .filter_map(|op| match op {
                DrawOp::Text(t)
                    if t.source.as_ref().is_some_and(|s| {
                        s.kind == ObjectKind::CrossTab && s.section == section_name
                    }) =>
                {
                    Some(t.text.clone())
                }
                _ => None,
            })
            .collect()
    };

    let rh_texts = texts_for("RH");
    for expected in ["Vancouver", "Victoria", "Toronto", "130.00"] {
        assert!(
            rh_texts.contains(&expected.to_string()),
            "report header cross-tab must aggregate full dataset ({expected} missing): {rh_texts:?}"
        );
    }

    let gh_texts = texts_for("GH1");
    // Group BC has col_total + grand_total = 30.00 (Vancouver 10.00 + Victoria 20.00); Group ON
    // has cell + row_total + col_total + grand_total = 100.00 for Toronto; neither group emits the
    // report-wide 130.00 total, and each city renders once.
    assert!(
        !gh_texts.contains(&"130.00".to_string()),
        "group cross-tab must not emit full-report total: {gh_texts:?}"
    );
    assert_eq!(gh_texts.iter().filter(|t| *t == "30.00").count(), 2);
    assert_eq!(gh_texts.iter().filter(|t| *t == "100.00").count(), 4);
    assert_eq!(
        gh_texts.iter().filter(|t| *t == "Vancouver").count(),
        1,
        "BC row should appear once: {gh_texts:?}"
    );
    assert_eq!(
        gh_texts.iter().filter(|t| *t == "Toronto").count(),
        1,
        "ON row should appear once: {gh_texts:?}"
    );
}

/// When a cross-tab template carries distinct summary objects for the corner grand total, row
/// grand total, and column grand total (with corner grand total appearing first in section order),
/// each position evaluates its own conditional formula — so a column-total `GridRowColumnValue`
/// formula is not masked by the corner grand total's formula.
#[test]
fn crosstab_col_total_template_uses_own_conditional_formula() {
    use rpt_model::{
        Color, CrossTabDimension, CrossTabObject, FieldObject, FieldRefKind, Font, FontColor,
        TextObject,
    };
    use rpt_pages::DrawOp;

    let make_field = |l, t, w, h, ref_kind, cond: Option<&str>| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        let mut fc = FontColor {
            font: Font {
                name: "Arial".into(),
                size_pt: 9.0,
                ..Default::default()
            },
            ..Default::default()
        };
        if let Some(expr) = cond {
            fc.condition_formulas
                .push(("Font_Color".into(), expr.into()));
        }
        o.kind = ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind,
            value_type: FieldValueType::Number,
            font_color: fc,
            ..Default::default()
        }));
        o
    };
    let make_text = |l, t, w, h| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Text(TextObject::default());
        o
    };

    let mut ct = CrossTabObject::default();
    ct.options.show_grid = true;
    ct.options.show_cell_margins = true;
    ct.rows = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.industry".into(),
            ..Default::default()
        },
    ];
    ct.columns = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.bucket".into(),
            ..Default::default()
        },
    ];
    let mut ct_obj = ReportObject::default();
    ct_obj.name = "CrossTab1".into();
    ct_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(7600),
        height: Twips(1320),
    };
    ct_obj.kind = ReportObjectKind::CrossTab(ct);

    let gt_col_hdr = make_text(5700, 100, 1800, 240);
    let col_hdr = make_field(3700, 100, 1800, 240, FieldRefKind::GroupName, None);
    let gt_row_hdr = make_text(100, 980, 3400, 240);
    let row_hdr = make_field(100, 540, 3400, 240, FieldRefKind::GroupName, None);
    // Deliberately list corner Grand Total and Row Total BEFORE Column Total, mirroring Crystal's
    // saved object order in R05.
    let grand_total_cell = make_field(
        5700,
        980,
        1800,
        240,
        FieldRefKind::Summary,
        Some("if CurrentFieldValue < 0 then Color(185, 28, 28) else Color(27, 42, 56)"),
    );
    let row_total_cell = make_field(
        5700,
        540,
        1800,
        240,
        FieldRefKind::Summary,
        Some("if CurrentFieldValue < 0 then Color(185, 28, 28) else Color(27, 42, 56)"),
    );
    let col_total_cell = make_field(
        3700,
        980,
        1800,
        240,
        FieldRefKind::Summary,
        Some("if GridRowColumnValue(\"t.bucket\") = \"90+ Days\" then Color(185, 28, 28) else Color(27, 42, 56)"),
    );
    let data_cell = make_field(
        3700,
        540,
        1800,
        240,
        FieldRefKind::Summary,
        Some("if GridRowColumnValue(\"t.bucket\") = \"90+ Days\" then Color(185, 28, 28) else Color(34, 34, 34)"),
    );

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(14400);
    report.print_options.content_height = Twips(10800);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportFooter,
        vec![section(
            AreaSectionKind::ReportFooter,
            "RF",
            1500,
            vec![
                ct_obj,
                gt_col_hdr,
                col_hdr,
                gt_row_hdr,
                row_hdr,
                grand_total_cell,
                row_total_cell,
                col_total_cell,
                data_cell,
            ],
        )],
    )];

    let saved = saved_data(
        &[
            ("t.industry", FieldValueType::String),
            ("t.bucket", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["Solar", "Current", "10"],
            &["Solar", "90+ Days", "75"],
            &["Wind", "90+ Days", "25"],
        ],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let crimson = Color {
        a: 255,
        r: 185,
        g: 28,
        b: 28,
    };
    let slate = Color {
        a: 255,
        r: 27,
        g: 42,
        b: 56,
    };
    let runs: Vec<&rpt_pages::TextRun> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t),
            _ => None,
        })
        .collect();

    // Column total under "90+ Days" is 100.00 and must evaluate col_total_cell_conds -> crimson.
    let overdue_col_total = runs
        .iter()
        .find(|r| r.text == "100.00" && r.color == crimson);
    assert!(
        overdue_col_total.is_some(),
        "expected '90+ Days' column total (100.00) in crimson; runs={:?}",
        runs.iter()
            .map(|r| (&r.text, (r.color.r, r.color.g, r.color.b)))
            .collect::<Vec<_>>()
    );
    // Corner grand total (110.00) evaluates grand_total_cell_conds -> slate.
    let grand_total = runs
        .iter()
        .find(|r| r.text == "110.00")
        .expect("grand total");
    assert_eq!(grand_total.color, slate);
}

/// Multiple cross-tabs in one report (plus unrelated summary definitions) must each render ONLY
/// the measures carried by their own decomposed `Summary` template fields, never leaking
/// report-wide summaries from sibling cross-tabs or group bands.
#[test]
fn crosstab_isolates_own_measures_from_sibling_crosstabs() {
    use rpt_model::{
        CrossTabDimension, CrossTabObject, FieldDef, FieldKindData, FieldObject, FieldRefKind,
        SummaryField, SummaryOperation, TextObject,
    };
    use rpt_pages::DrawOp;

    let make_field = |l, t, w, h, ref_kind, ds: &str| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind,
            data_source: ds.into(),
            value_type: FieldValueType::Number,
            ..Default::default()
        }));
        o
    };
    let make_text = |l, t, w, h| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Text(TextObject::default());
        o
    };
    let build_ct_section = |sec_name: &str, ct_name: &str, ds_expr: &str| {
        let mut ct = CrossTabObject::default();
        ct.options.show_grid = true;
        ct.options.show_cell_margins = true;
        ct.rows = vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "t.region".into(),
                ..Default::default()
            },
        ];
        ct.columns = vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "t.status".into(),
                ..Default::default()
            },
        ];
        let mut ct_obj = ReportObject::default();
        ct_obj.name = ct_name.into();
        ct_obj.bounds = Rect {
            left: Twips(0),
            top: Twips(0),
            width: Twips(5600),
            height: Twips(1320),
        };
        ct_obj.kind = ReportObjectKind::CrossTab(ct);
        section(
            AreaSectionKind::ReportFooter,
            sec_name,
            1500,
            vec![
                ct_obj,
                make_text(3700, 100, 1800, 240),
                make_field(1700, 100, 1800, 240, FieldRefKind::GroupName, ""),
                make_text(100, 980, 1400, 240),
                make_field(100, 540, 1400, 240, FieldRefKind::GroupName, ""),
                make_field(3700, 980, 1800, 240, FieldRefKind::Summary, ds_expr),
                make_field(3700, 540, 1800, 240, FieldRefKind::Summary, ds_expr),
                make_field(1700, 980, 1800, 240, FieldRefKind::Summary, ds_expr),
                make_field(1700, 540, 1800, 240, FieldRefKind::Summary, ds_expr),
            ],
        )
    };

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![
        FieldDef {
            kind: FieldKindData::Summary(SummaryField {
                operation: SummaryOperation::Count,
                summarized_field: "t.id".into(),
                ..Default::default()
            }),
            ..FieldDef::default()
        },
        FieldDef {
            kind: FieldKindData::Summary(SummaryField {
                operation: SummaryOperation::Sum,
                summarized_field: "t.amt".into(),
                ..Default::default()
            }),
            ..FieldDef::default()
        },
    ];
    report.print_options.content_width = Twips(14400);
    report.print_options.content_height = Twips(10800);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportFooter,
        vec![
            build_ct_section("RF_Count", "CT_Count", "Count ({t.id})"),
            build_ct_section("RF_Sum", "CT_Sum", "Sum ({t.amt})"),
        ],
    )];

    let saved = saved_data(
        &[
            ("t.id", FieldValueType::Number),
            ("t.region", FieldValueType::String),
            ("t.status", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["1", "APAC", "PAID", "250"], &["2", "APAC", "PAID", "750"]],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    let texts_for = |obj_name: &str| -> Vec<String> {
        doc.pages[0]
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Text(t)
                    if t.source.as_ref().and_then(|s| s.object_name.as_deref())
                        == Some(obj_name) =>
                {
                    Some(t.text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let count_texts = texts_for("CT_Count");
    let sum_texts = texts_for("CT_Sum");
    assert!(
        count_texts.iter().all(|t| !t.contains("1,000")),
        "CT_Count must not leak Sum(t.amt): {count_texts:?}"
    );
    assert!(
        sum_texts.iter().any(|t| t.contains("1,000")),
        "CT_Sum must contain Sum(t.amt)=1,000: {sum_texts:?}"
    );
    assert!(
        sum_texts.iter().all(|t| t != "2.00" && t != "2"),
        "CT_Sum must not leak Count(t.id): {sum_texts:?}"
    );
}

/// When an outer row dimension sets `suppress_label = true`, its empty header column collapses
/// completely out of the rendered grid (matching Crystal SP40), and an explicitly authored total
/// cell with no conditional formulas does not inherit the data cell's `Back_Color`.
#[test]
fn crosstab_suppress_label_collapses_column_and_unformatted_totals_stay_unshaded() {
    use rpt_model::{
        Color, CrossTabDimension, CrossTabObject, FieldObject, FieldRefKind, TextObject,
    };
    use rpt_pages::DrawOp;

    let make_field = |l, t, w, h, ref_kind, ds: &str| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Field(Box::new(FieldObject {
            ref_kind,
            data_source: ds.into(),
            value_type: FieldValueType::Number,
            ..Default::default()
        }));
        o
    };
    let make_text = |l, t, w, h| {
        let mut o = ReportObject::default();
        o.bounds = Rect {
            left: Twips(l),
            top: Twips(t),
            width: Twips(w),
            height: Twips(h),
        };
        o.kind = ReportObjectKind::Text(TextObject::default());
        o
    };

    let mut ct = CrossTabObject::default();
    ct.options.show_grid = true;
    ct.options.show_cell_margins = true;
    ct.rows = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.region".into(),
            suppress_label: true,
            suppress_subtotal: true,
            ..Default::default()
        },
        CrossTabDimension {
            field_ref: "t.cat".into(),
            ..Default::default()
        },
    ];
    ct.columns = vec![
        CrossTabDimension::default(),
        CrossTabDimension {
            field_ref: "t.fy".into(),
            ..Default::default()
        },
    ];
    let mut ct_obj = ReportObject::default();
    ct_obj.name = "CrossTab2".into();
    ct_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(7600),
        height: Twips(1760),
    };
    ct_obj.kind = ReportObjectKind::CrossTab(ct);

    let mut data_cell = make_field(4000, 540, 1600, 240, FieldRefKind::Summary, "Sum ({t.amt})");
    data_cell.border.condition_formulas.push((
        "Back_Color".into(),
        "If CurrentFieldValue > 50 Then Color(220, 252, 231) Else crNoColor".into(),
    ));

    let mut report = Report::default();
    report.data_definition.field_definitions = vec![crosstab_measure_def()];
    report.print_options.content_width = Twips(14400);
    report.print_options.content_height = Twips(10800);
    report.report_definition.areas = vec![area(
        AreaSectionKind::ReportFooter,
        vec![section(
            AreaSectionKind::ReportFooter,
            "RF",
            2000,
            vec![
                ct_obj,
                make_text(5800, 100, 1600, 240),
                make_field(4000, 100, 1600, 240, FieldRefKind::GroupName, ""),
                make_text(100, 1420, 3700, 240),
                make_field(100, 540, 1400, 680, FieldRefKind::GroupName, ""),
                make_field(1700, 540, 2100, 240, FieldRefKind::GroupName, ""),
                make_field(
                    5800,
                    1420,
                    1600,
                    240,
                    FieldRefKind::Summary,
                    "Sum ({t.amt})",
                ),
                make_field(5800, 540, 1600, 240, FieldRefKind::Summary, "Sum ({t.amt})"),
                make_field(
                    4000,
                    1420,
                    1600,
                    240,
                    FieldRefKind::Summary,
                    "Sum ({t.amt})",
                ),
                data_cell,
            ],
        )],
    )];

    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.cat", FieldValueType::String),
            ("t.fy", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["APAC", "Solar", "FY22", "100"]],
    );
    let ds = build_dataset(&SavedDataSource::new(&saved), &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let doc = layout(&report, &ds, &formulas);

    // 1. Only 1 row-label column should exist: "Solar" starts at x = pad (100), not shifted right
    //    past a collapsed 1600-twip outer region column.
    let solar = doc.pages[0]
        .ops
        .iter()
        .find_map(|op| match op {
            DrawOp::Text(t) if t.text == "Solar" => Some(t),
            _ => None,
        })
        .expect("Solar row label");
    assert_eq!(
        solar.bounds.left.0, 100,
        "suppressed outer row label column must collapse completely"
    );

    // 2. Only the single data cell (100 > 50) gets the mint-green fill; row total, column total,
    //    and corner grand total have explicit empty condition templates and stay unshaded.
    let mint = Color {
        a: 255,
        r: 220,
        g: 252,
        b: 231,
    };
    let mint_fills = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill == Some(rpt_pages::Fill::Solid(mint))))
        .count();
    assert_eq!(
        mint_fills, 1,
        "only the data cell should be shaded; explicitly unformatted total cells must stay unshaded"
    );
}

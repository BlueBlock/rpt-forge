use super::*;

/// A chart object in the detail band over multiple rows produces exactly ONE unsupported-object
/// diagnostic (deduped across records), tagged with the object name.
#[test]
fn chart_emits_one_unsupported_diagnostic_deduped() {
    use crate::layout;
    use rpt_pages::DiagnosticKind;

    let saved = saved_data(
        &[("t.x", FieldValueType::Number)],
        &[&["1"], &["2"], &["3"]],
    );
    let mut report = tiny_report(15840);
    // Add a chart to the detail section (over 3 rows → 3 placements, one diagnostic after dedup).
    report.report_definition.areas[1].sections[0]
        .objects
        .push(chart_object("Graph1", 0));
    let src = SavedDataSource::new(&saved);
    let ds = build_dataset(&src, &report.data_definition);
    let formulas = rpt_data::compile_formulas(&report.data_definition);

    let doc = layout(&report, &ds, &formulas);
    let charts: Vec<_> = doc
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::UnsupportedObject)
        .collect();
    assert_eq!(
        charts.len(),
        1,
        "one deduped diagnostic: {:?}",
        doc.diagnostics
    );
    assert_eq!(charts[0].source.as_deref(), Some("Graph1"));
}

#[test]
fn push_diag_dedups_identical() {
    use crate::{push_diag, DiagSink};
    use rpt_pages::{Diagnostic, DiagnosticKind};
    let sink: DiagSink = std::cell::RefCell::new(Vec::new());
    let d = || Diagnostic::warn(DiagnosticKind::FormulaError, "boom").with_source("f1");
    push_diag(&sink, d());
    push_diag(&sink, d()); // identical → dropped
    push_diag(
        &sink,
        Diagnostic::warn(DiagnosticKind::FormulaError, "boom").with_source("f2"),
    ); // different source → kept
    assert_eq!(sink.into_inner().len(), 2);
}

#[test]
fn chart_summary_op_parses_the_axis_title_operation() {
    use crate::aggregate::chart_summary_op;
    use rpt_model::SummaryOperation as Op;
    assert_eq!(chart_summary_op("Sum of id"), Some(Op::Sum));
    assert_eq!(
        chart_summary_op("Count of Command.some_field"),
        Some(Op::Count)
    );
    assert_eq!(
        chart_summary_op("Distinct Count of x"),
        Some(Op::DistinctCount)
    );
    assert_eq!(chart_summary_op("Average of amt"), Some(Op::Average));
    assert_eq!(chart_summary_op("Maximum of d"), Some(Op::Maximum));
    // No "<op> of …" prefix → no operation.
    assert_eq!(chart_summary_op("created_at"), None);
    assert_eq!(chart_summary_op(""), None);
}

#[test]
fn chart_computes_group_aggregation_from_axis_title() {
    use rpt_model::{ChartObject, Group};
    // A grouped report (by region) with a chart whose value binding is "Sum of amt". The chart's
    // aggregation is not a declared summary field, so the layout must compute it per group from the
    // axis title rather than render an empty placeholder.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    let mut g = Group::default();
    g.condition_field = "t.region".into();
    report.data_definition.groups = vec![g];

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);

    // The series was computed (Sum of amt per region: A=30, B=100), so no empty-placeholder warning.
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")),
        "chart should compute a series, diagnostics: {:?}",
        doc.diagnostics
    );
    // Both category bars are labelled on the page.
    let texts: Vec<&str> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"A") && texts.contains(&"B"),
        "category labels: {texts:?}"
    );
}

#[test]
fn chart_series_ungrouped_buckets_string_category_and_sums() {
    use crate::aggregate::{chart_series_ungrouped, LabelPeriod};
    use crate::Locale;
    use rpt_model::SummaryOperation;
    // The report has no grouping, so the chart builds its own category grouping from the detail rows:
    // Sum of amt per region — A=30, B=100 — in first-seen order.
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let ds = ungrouped_dataset(&saved);
    let series = chart_series_ungrouped(
        &ds,
        &Locale::default(),
        "t.region",
        Some("t.amt"),
        Some(SummaryOperation::Sum),
        LabelPeriod::Monthly,
    );
    assert_eq!(
        series,
        vec![("A".to_string(), 30.0), ("B".to_string(), 100.0)]
    );
}

#[test]
fn chart_series_ungrouped_buckets_temporal_category_by_month_ascending() {
    use crate::aggregate::{chart_series_ungrouped, LabelPeriod};
    use crate::Locale;
    use rpt_model::SummaryOperation;
    // A date category buckets by calendar month (rows fed out of order); the buckets come back
    // temporally ascending: Jan (5+15=20) then Feb (100).
    let saved = saved_data(
        &[
            ("t.d", FieldValueType::Date),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["2024-02-05", "100"],
            &["2024-01-10", "5"],
            &["2024-01-20", "15"],
        ],
    );
    let ds = ungrouped_dataset(&saved);
    let series = chart_series_ungrouped(
        &ds,
        &Locale::default(),
        "t.d",
        Some("t.amt"),
        Some(SummaryOperation::Sum),
        LabelPeriod::Monthly,
    );
    let values: Vec<f64> = series.iter().map(|(_, v)| *v).collect();
    assert_eq!(values, vec![20.0, 100.0], "two monthly buckets, ascending");
    // Monthly buckets read as M/YYYY (no leading zero), matching the engine, not a full localized date.
    let labels: Vec<&str> = series.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(labels, vec!["1/2024", "2/2024"], "monthly bucket labels");
}

#[test]
fn chart_series_ungrouped_honours_weekly_period() {
    use crate::aggregate::{chart_series_ungrouped, LabelPeriod};
    use crate::Locale;
    use rpt_model::SummaryOperation;
    // The same three January dates that collapse to one MONTHLY bucket fall into three distinct
    // WEEKLY buckets, keyed by the Sunday week-start and labelled M/d/yyyy (matching the engine's
    // weekly category axis). 2024-01-03 is a Wednesday (week of 2023-12-31), 2024-01-10 the next
    // week (2024-01-07), 2024-01-20 the week of 2024-01-14.
    let saved = saved_data(
        &[
            ("t.d", FieldValueType::Date),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["2024-01-20", "15"],
            &["2024-01-03", "5"],
            &["2024-01-10", "10"],
        ],
    );
    let ds = ungrouped_dataset(&saved);
    let series = chart_series_ungrouped(
        &ds,
        &Locale::default(),
        "t.d",
        Some("t.amt"),
        Some(SummaryOperation::Sum),
        LabelPeriod::Weekly,
    );
    let labels: Vec<&str> = series.iter().map(|(l, _)| l.as_str()).collect();
    let values: Vec<f64> = series.iter().map(|(_, v)| *v).collect();
    assert_eq!(
        labels,
        vec!["12/31/2023", "1/7/2024", "1/14/2024"],
        "three weekly buckets, week-start labelled M/d/yyyy, ascending"
    );
    assert_eq!(values, vec![5.0, 10.0, 15.0], "one row per weekly bucket");
}

/// A per-category-colored bar chart draws a per-category legend (each category label appears twice:
/// once on the X axis, once in the legend). A single-color area/line chart never lists categories:
/// with a derivable series name it draws one entry naming the series, and without one it draws no
/// legend at all — so either way each category appears exactly once.
#[test]
fn area_and_line_legend_their_series_never_their_categories() {
    use rpt_model::ChartGraphType as Gt;
    let count = |texts: &[String], want: &str| texts.iter().filter(|t| *t == want).count();

    let bar = chart_render_texts(Gt::Bar);
    assert_eq!(
        count(&bar, "Alpha"),
        2,
        "bar legend repeats the category: {bar:?}"
    );
    assert_eq!(
        count(&bar, "Gamma"),
        2,
        "bar legend repeats the category: {bar:?}"
    );

    let area = chart_render_texts(Gt::Area);
    assert_eq!(
        count(&area, "Alpha"),
        1,
        "area draws no per-category legend: {area:?}"
    );

    let line = chart_render_texts(Gt::Line);
    assert_eq!(
        count(&line, "Alpha"),
        1,
        "line draws no per-category legend: {line:?}"
    );
}

#[test]
fn chart_series_multi_binds_one_series_per_second_group_value() {
    use crate::aggregate::chart_series_multi;
    use crate::Locale;
    use rpt_model::ChartObject;
    // A chart bound to a SECOND category dimension (created_at × lot) with a single value field draws
    // one series per distinct secondary value — not one series per value field. Primary categories are
    // the monthly buckets of created_at; the two lots each become a series carrying Sum of amt.
    let saved = saved_data(
        &[
            ("t.d", FieldValueType::Date),
            ("t.lot", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["2024-01-05", "L1", "10"],
            &["2024-01-20", "L1", "5"],
            &["2024-02-10", "L1", "100"],
            &["2024-01-15", "L2", "7"],
            &["2024-02-01", "L2", "3"],
            &["2024-02-25", "L2", "40"],
        ],
    );
    let ds = ungrouped_dataset(&saved);
    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["Sum of t.amt".into()];
    cdef.category_refs = vec!["t.d".into(), "t.lot".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    cdef.definition.category_period = Some(rpt_model::ChartCategoryPeriod::Monthly);

    let (categories, series) = chart_series_multi(&ds, &Locale::default(), &cdef);
    // Two monthly primary categories, ascending.
    assert_eq!(categories, vec!["1/2024".to_string(), "2/2024".to_string()]);
    // One series per distinct lot (first-seen order), each a per-month Sum of amt.
    assert_eq!(series.len(), 2, "one series per second-group value");
    assert_eq!(series[0], ("L1".to_string(), vec![15.0, 100.0]));
    assert_eq!(series[1], ("L2".to_string(), vec![7.0, 43.0]));
}

#[test]
fn chart_series_multi_single_dimension_keeps_value_field_series() {
    use crate::aggregate::chart_series_multi;
    use crate::Locale;
    use rpt_model::ChartObject;
    // With a single category dimension, the multi-series path is unchanged: one series per value field
    // over the chart's own category buckets (here a single value field → a single series).
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let ds = ungrouped_dataset(&saved);
    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["Sum of t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();

    let (categories, series) = chart_series_multi(&ds, &Locale::default(), &cdef);
    assert_eq!(categories, vec!["A".to_string(), "B".to_string()]);
    assert_eq!(series.len(), 1, "single value field → single series");
    assert_eq!(series[0], ("t.amt".to_string(), vec![30.0, 100.0]));
}

#[test]
fn chart_ungrouped_report_renders_non_empty_series() {
    use rpt_model::{ChartGraphType, ChartObject};
    // Reproduces the funnel/radar case: the chart groups only inside itself, the report body is not
    // grouped. The chart must still plot a series (no empty-placeholder warning).
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    // Deliberately no report groups.

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    cdef.definition.graph_type = ChartGraphType::Funnel;
    cdef.definition.legend_visible = true;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")),
        "ungrouped chart should build its own series, diagnostics: {:?}",
        doc.diagnostics
    );
    // The funnel renderer draws its category labels from the chart's own grouping.
    let texts: Vec<&str> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"A") && texts.contains(&"B"),
        "category labels: {texts:?}"
    );
}

#[test]
fn chart_grouped_report_prefers_fast_path_over_own_grouping() {
    use rpt_model::{ChartObject, Group};
    // The report IS grouped (by region), but the chart's category binding names a different field.
    // The fast path (report groups) must win, so the series is the two region groups — not buckets
    // built from the category field. If the fallback ran on the (unresolvable) category field, the
    // series would be empty and a "no group series" warning would fire.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    let mut g = Group::default();
    g.condition_field = "t.region".into();
    report.data_definition.groups = vec![g];

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.absent".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")),
        "grouped chart should use the fast path, diagnostics: {:?}",
        doc.diagnostics
    );
    let texts: Vec<&str> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    // The category labels are the report group keys (region), proving the fast path was taken.
    assert!(
        texts.contains(&"A") && texts.contains(&"B"),
        "fast-path category labels: {texts:?}"
    );
}

#[test]
fn chart_multi_series_ungrouped_report_builds_own_categories() {
    use rpt_model::{ChartGraphType, ChartObject};
    // A 2-D multi-series bar chart (two data bindings) over an ungrouped report: the multi-series path
    // must build the chart's own category buckets from the detail rows rather than the report groups.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.a".into(), "t.b".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.graph_type = ChartGraphType::Bar;
    cdef.definition.data_axis_title = "Sum of a".into();
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.a", FieldValueType::Number),
            ("t.b", FieldValueType::Number),
        ],
        &[&["A", "10", "1"], &["B", "20", "2"]],
    );
    let doc = rendered(&report, &saved);
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")),
        "ungrouped multi-series chart should build its own series, diagnostics: {:?}",
        doc.diagnostics
    );
    let texts: Vec<&str> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"A") && texts.contains(&"B"),
        "multi-series category labels: {texts:?}"
    );
}

#[test]
fn line_chart_draws_a_connecting_polyline() {
    use rpt_model::{ChartGraphType, ChartObject, Group};
    // Same grouped setup as the aggregation test, but a Line chart: it must draw a polyline (segments
    // beyond the two axes) and emit no "not yet supported" diagnostic.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    let mut g = Group::default();
    g.condition_field = "t.region".into();
    report.data_definition.groups = vec![g];

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    cdef.definition.graph_type = ChartGraphType::Line;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);

    // A Line chart is supported → no fallback diagnostic.
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("not yet supported")),
        "line chart should be supported: {:?}",
        doc.diagnostics
    );
    // Two axes + at least one polyline segment (2 categories → 1 segment).
    let lines = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Line(_)))
        .count();
    assert!(
        lines >= 3,
        "expected axes + a polyline segment, got {lines} line ops"
    );
}

#[test]
fn multi_series_line_chart_draws_one_polyline_per_binding() {
    use rpt_model::{ChartGraphType, ChartObject};
    // A 2-D line chart bound to two data series must take the multi-series path: one polyline per
    // binding (two segments for two categories → ≥ 4 line ops beyond nothing) with a marker per
    // series·category and a legend naming each series. No "not yet supported" / "no group series"
    // diagnostic.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.a".into(), "t.b".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.graph_type = ChartGraphType::Line;
    cdef.definition.data_axis_title = "Sum of a".into();
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(8000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.a", FieldValueType::Number),
            ("t.b", FieldValueType::Number),
        ],
        &[&["A", "10", "1"], &["B", "20", "2"]],
    );
    let doc = rendered(&report, &saved);

    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")
                || d.message.contains("not yet supported")),
        "multi-series line should build its own series and be supported: {:?}",
        doc.diagnostics
    );
    // Two series each with one segment across the two categories, plus the value-axis baseline (X)
    // and category axis (Y): ≥ 2 segments + axes.
    let lines = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Line(_)))
        .count();
    assert!(
        lines >= 4,
        "expected axes + one segment per series: {lines}"
    );
    // One marker (rect) per series·category = 4.
    let markers = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(_)))
        .count();
    assert!(
        markers >= 4,
        "expected a marker per series·category: {markers}"
    );
    // Two independent series cycle two palette colors (a single-series chart uses one). Adjacent
    // markers share a color (same series); the boundary between series changes the fill.
    let fills: Vec<_> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Rect(r) => r.fill.clone(),
            _ => None,
        })
        .collect();
    assert!(fills.len() >= 4, "markers carry fills: {fills:?}");
    assert!(
        fills.windows(2).any(|w| w[0] != w[1]),
        "two series use two palette colors"
    );
}

#[test]
fn pie_chart_draws_filled_polygon_slices() {
    use rpt_model::{ChartGraphType, ChartObject, Group};
    // A Pie chart over the grouped data: one filled polygon wedge per category, no axes, and no
    // "not yet supported" diagnostic.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    let mut g = Group::default();
    g.condition_field = "t.region".into();
    report.data_definition.groups = vec![g];

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    cdef.definition.graph_type = ChartGraphType::Pie;
    // Turn the legend on so this also proves a non-bar type composes with the legend band (the legend
    // is reserved before the type dispatch, so pie draws into the reduced body while the swatches sit
    // in the band).
    cdef.definition.legend_visible = true;
    cdef.definition.legend_position = rpt_model::ChartLegendPosition::Right;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(6000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                6000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);

    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("not yet supported")),
        "pie chart should be supported: {:?}",
        doc.diagnostics
    );
    // Two categories → two filled polygon slices.
    let polys = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Polygon(p) if p.closed && p.fill.is_some()))
        .count();
    assert_eq!(polys, 2, "expected 2 pie slices, got {polys}");
    // The legend composed with the pie: one 150-twip swatch square per category.
    let swatches = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.bounds.width.0 == 150 && r.bounds.height.0 == 150))
        .count();
    assert_eq!(swatches, 2, "expected 2 legend swatches, got {swatches}");
}

#[test]
fn riser_3d_chart_dispatches_to_the_perspective_path() {
    use rpt_model::{ChartGraphType, ChartObject, Group};
    // A 3-D riser chart over the grouped data: it routes to the perspective renderer (filled polygon
    // faces, no bar rects), records the view-angle-approximation diagnostic, and does NOT record the
    // generic "not yet supported" fallback diagnostic.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    let mut g = Group::default();
    g.condition_field = "t.region".into();
    report.data_definition.groups = vec![g];

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.region".into()];
    cdef.definition.data_axis_title = "Sum of amt".into();
    cdef.definition.graph_type = ChartGraphType::Riser3D;
    assert!(cdef.definition.is_3d(), "Riser3D is a 3-D family");
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.region", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "20"], &["B", "100"]],
    );
    let doc = rendered(&report, &saved);

    // The 3-D path draws filled polygon faces (the room's nine + 3 per riser), no bar rects.
    let polys = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Polygon(p) if p.closed && p.fill.is_some()))
        .count();
    // 2 categories (single series) → the room's nine faces + 3 faces × 2 risers = 15.
    assert_eq!(
        polys,
        9 + 6,
        "expected the room + 3 faces/riser, got {polys}"
    );
    // The default (Standard) view angle is decoded and rendered at its native angle, so no
    // approximation diagnostic fires; nor does the generic bar-fallback one.
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("view-angle preset")),
        "default (Standard) 3-D chart records no view-angle diagnostic: {:?}",
        doc.diagnostics
    );
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("not yet supported")),
        "3-D chart must not record the bar-fallback diagnostic: {:?}",
        doc.diagnostics
    );

    // A non-default preset is rendered at an approximated angle (its disk byte→preset mapping is not
    // decoded), so it DOES record the approximation diagnostic.
    let mut report2 = report.clone();
    if let Some(obj) = report2.report_definition.areas[0].sections[0]
        .objects
        .first_mut()
    {
        if let ReportObjectKind::Chart(c) = &mut obj.kind {
            c.definition.view_angle = rpt_model::ChartViewAngle::BirdsEyeView;
        }
    }
    let doc2 = rendered(&report2, &saved);
    assert!(
        doc2.diagnostics
            .iter()
            .any(|d| d.message.contains("non-default view-angle preset")),
        "non-default 3-D view angle records the approximation diagnostic: {:?}",
        doc2.diagnostics
    );
}

#[test]
fn gantt_chart_draws_one_horizontal_bar_per_record() {
    use rpt_model::{ChartGraphType, ChartObject};
    // A Gantt chart binds two date fields (start, end) and draws one horizontal bar per DETAIL record
    // spanning [start..end] on a date axis — not a group summary. The report is ungrouped, so this
    // also proves the per-record path bypasses the (empty) group-series path.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.start".into(), "t.finish".into()];
    cdef.definition.graph_type = ChartGraphType::Gantt;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(8000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.start", FieldValueType::Date),
            ("t.finish", FieldValueType::Date),
        ],
        &[
            &["2024-01-01", "2024-01-10"],
            &["2024-01-05", "2024-01-08"],
            &["2024-01-20", "2024-01-31"],
        ],
    );
    let doc = rendered(&report, &saved);

    // Not the empty-placeholder path: the per-record series is built, no "no group series" warning.
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series") || d.message.contains("no datable")),
        "gantt should build a per-record series: {:?}",
        doc.diagnostics
    );
    // One horizontal bar per detail record (three), stacked top-to-bottom on the date axis.
    let bars: Vec<(i32, i32, i32)> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Rect(r) => Some((r.bounds.left.0, r.bounds.top.0, r.bounds.width.0)),
            _ => None,
        })
        .collect();
    assert_eq!(bars.len(), 3, "one bar per record: {bars:?}");
    assert!(
        bars[0].1 < bars[1].1 && bars[1].1 < bars[2].1,
        "records stack top-to-bottom: {bars:?}"
    );
    // Record 3 starts on 1/20, right of record 1's 1/1; record 1's 9-day span is wider than
    // record 2's 3-day span.
    assert!(bars[2].0 > bars[0].0, "later start further right: {bars:?}");
    assert!(bars[0].2 > bars[1].2, "longer span is wider: {bars:?}");
}

#[test]
fn legend_reserves_a_band_on_each_side() {
    use crate::chart::{legend, ChartStyle, LegendPosition as LP};
    let rect = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    let series = vec![
        ("A".to_string(), 1.0),
        ("B".to_string(), 2.0),
        ("C".to_string(), 3.0),
    ];

    // Each position shrinks the body rect on the correct side and draws swatch + label ops.
    let (ops_r, body_r) = legend(
        ChartStyle::test(rect.height),
        rect,
        LP::Right,
        &series,
        false,
        "S",
        "G",
    );
    assert!(
        body_r.width.0 < rect.width.0 && body_r.left.0 == rect.left.0,
        "Right shrinks width, keeps left"
    );
    let (_ops_l, body_l) = legend(
        ChartStyle::test(rect.height),
        rect,
        LP::Left,
        &series,
        false,
        "S",
        "G",
    );
    assert!(
        body_l.width.0 < rect.width.0 && body_l.left.0 > rect.left.0,
        "Left shrinks width, pushes left in"
    );
    let (_ops_t, body_t) = legend(
        ChartStyle::test(rect.height),
        rect,
        LP::Top,
        &series,
        false,
        "S",
        "G",
    );
    assert!(
        body_t.height.0 < rect.height.0 && body_t.top.0 > rect.top.0,
        "Top shrinks height, pushes top down"
    );
    let (_ops_b, body_b) = legend(
        ChartStyle::test(rect.height),
        rect,
        LP::Bottom,
        &series,
        false,
        "S",
        "G",
    );
    assert!(
        body_b.height.0 < rect.height.0 && body_b.top.0 == rect.top.0,
        "Bottom shrinks height, keeps top"
    );

    // One enclosing border box + one color swatch (filled Rect) + one label (Text) per entry.
    let borders = ops_r
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill.is_none() && r.stroke.is_some()))
        .count();
    let swatches = ops_r
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill.is_some()))
        .count();
    let labels = ops_r
        .iter()
        .filter(|op| matches!(op, DrawOp::Text(_)))
        .count();
    assert_eq!(borders, 1, "one border box around the legend");
    assert_eq!(swatches, 3, "one swatch per entry");
    assert_eq!(labels, 3, "one label per entry");
}

/// The single-color families legend the summary they plot, the way the engine does: one entry
/// reading `Sum of amt`, and never the category list the per-category families draw.
#[test]
fn a_single_color_family_legends_its_series_by_name() {
    use rpt_model::ChartGraphType as Gt;
    let count = |texts: &[String], want: &str| texts.iter().filter(|t| *t == want).count();

    for gt in [Gt::Area, Gt::Line] {
        let texts = chart_render_texts_bound(gt, "Sum ({t.amt}, {t.cat}, \"daily\")");
        assert_eq!(
            count(&texts, "Sum of amt"),
            1,
            "{gt:?} legends the series it plots: {texts:?}"
        );
        assert_eq!(
            count(&texts, "Alpha"),
            1,
            "{gt:?} still draws no category legend: {texts:?}"
        );
    }
}

#[test]
fn histogram_chart_bins_per_category_summaries_when_grouped() {
    use rpt_model::{ChartGraphType, ChartObject};
    // A histogram with an "on change of" category aggregates the value binding per category before
    // binning, rather than binning raw detail rows. Here category "A" sums to 55 (10 + 45) and "B"
    // sums to 5, so the nice bin boundaries span 0..60 (step 10) rather than 0..50.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.amt".into()];
    cdef.category_refs = vec!["t.cat".into()];
    cdef.definition.graph_type = ChartGraphType::Histogram;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.cat", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[&["A", "10"], &["A", "45"], &["B", "5"]],
    );
    let doc = rendered(&report, &saved);
    let texts: Vec<String> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    // Per-category sums are 55 and 5 → nice scale 0..60 (step 10), so "60" appears as upper bound
    // and exactly two bars are drawn (bins [0,10) and [50,60]).
    assert!(
        texts.iter().any(|t| t == "60"),
        "expected upper bin boundary 60 from per-category sum 55: {texts:?}"
    );
    let bars = doc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill.is_some()))
        .count();
    assert_eq!(bars, 2, "only the two populated bins emit bars");
}

#[test]
fn stock_chart_formats_currency_ticks_and_skips_flat_ohlc_stubs() {
    use rpt_model::{ChartGraphType, ChartObject};
    // An OHLC stock chart (subtype 101) with only 2 bindings (min/max) must NOT fabricate open/close
    // ticks on single-row slots, skips flat (high == low) bars, and formats Y ticks with the
    // locale's currency symbol.
    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);

    let mut cdef = ChartObject::default();
    cdef.data_refs = vec!["t.total".into(), "t.total".into()];
    cdef.category_refs = vec!["t.day".into()];
    cdef.definition.graph_type = ChartGraphType::Stock;
    cdef.definition.graph_subtype = 101;
    let mut chart = ReportObject::default();
    chart.name = "Graph1".into();
    chart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(6000),
        height: Twips(4000),
    };
    chart.kind = ReportObjectKind::Chart(Box::new(cdef));
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4000,
                vec![chart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.day", FieldValueType::String),
            ("t.total", FieldValueType::Number),
        ],
        &[&["D1", "50"], &["D1", "200"], &["D2", "120"]],
    );
    let doc = rendered(&report, &saved);
    let texts: Vec<String> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t == "$0") && texts.iter().any(|t| t == "$200"),
        "stock Y-axis ticks should carry currency symbol: {texts:?}"
    );
    // Exactly one hi-lo bar (D1 spans 50..200; flat D2 emits no bar), plus the grey backdrop rect.
    let blue_bars = doc.pages[0]
        .ops
        .iter()
        .filter(|op| {
            matches!(
                op,
                DrawOp::Rect(r) if r.fill == Some(rpt_model::Color { a: 255, r: 0x3a, g: 0x65, b: 0x98 }.into())
            )
        })
        .count();
    assert_eq!(blue_bars, 1, "only D1 has a non-zero hi-lo range");
}

/// A cross-tab-bound chart (`ChartLayoutType::CrossTab`) stores no `category_refs` or `data_refs`
/// of its own; it resolves its category dimension and measure from the sibling `CrossTabObject`
/// and renders bars in ascending category order with no empty-placeholder diagnostic.
#[test]
fn crosstab_chart_renders_bound_dimension_and_measure() {
    use rpt_model::{
        ChartLayoutType, ChartObject, CrossTabDimension, CrossTabObject, FieldDef, FieldKindData,
        SummaryField, SummaryOperation,
    };

    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.data_definition.field_definitions.push(FieldDef {
        kind: FieldKindData::Summary(SummaryField {
            operation: SummaryOperation::Sum,
            summarized_field: "Orders.Order Amount".into(),
            ..Default::default()
        }),
        ..FieldDef::default()
    });

    let ct = CrossTabObject {
        rows: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "Customer.Region".into(),
                ..Default::default()
            },
        ],
        columns: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "Product_Type.Product Type Name".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let mut ct_obj = ReportObject::default();
    ct_obj.name = "CrossTab1".into();
    ct_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(4600),
        width: Twips(8000),
        height: Twips(2000),
    };
    ct_obj.kind = ReportObjectKind::CrossTab(ct);

    let mut cdef = ChartObject::default();
    cdef.definition.layout_type = ChartLayoutType::CrossTab;
    cdef.definition.title = "Sales by Product Type".into();
    cdef.definition.group_axis_title = "Product Type Name".into();
    cdef.definition.data_axis_title = "Sum of Order Amount".into();
    let mut chart_obj = ReportObject::default();
    chart_obj.name = "Graph1".into();
    chart_obj.bounds = Rect {
        left: Twips(60),
        top: Twips(40),
        width: Twips(7200),
        height: Twips(4320),
    };
    chart_obj.kind = ReportObjectKind::Chart(Box::new(cdef));

    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "ReportHeaderSection1",
                7000,
                vec![chart_obj, ct_obj],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(
                AreaSectionKind::Detail,
                "DetailSection1",
                240,
                vec![],
            )],
        ),
    ];

    // Feed product types out of alphabetical order to confirm ascending cross-tab ordering.
    let saved = saved_data(
        &[
            ("Customer.Region", FieldValueType::String),
            ("Product_Type.Product Type Name", FieldValueType::String),
            ("Orders.Order Amount", FieldValueType::Number),
        ],
        &[
            &["ON", "Helmets", "40"],
            &["BC", "Competition", "100"],
            &["ON", "Competition", "50"],
            &["PQ", "Gloves", "25"],
        ],
    );

    let ds = ungrouped_dataset(&saved);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let ReportObjectKind::Chart(ref chart_ref) =
        report.report_definition.areas[0].sections[0].objects[0].kind
    else {
        panic!("expected chart");
    };
    let series = crate::aggregate::crosstab_chart_series(
        &report,
        &ds,
        &formulas,
        &crate::Locale::default(),
        "ReportHeaderSection1",
        chart_ref,
    );
    assert_eq!(
        series,
        vec![
            ("Competition".to_string(), 150.0),
            ("Gloves".to_string(), 25.0),
            ("Helmets".to_string(), 40.0),
        ]
    );

    // Matching a row dimension via `group_axis_title` charts the row axis instead.
    let mut row_chart = (**chart_ref).clone();
    row_chart.definition.group_axis_title = "Region".into();
    let row_series = crate::aggregate::crosstab_chart_series(
        &report,
        &ds,
        &formulas,
        &crate::Locale::default(),
        "ReportHeaderSection1",
        &row_chart,
    );
    assert_eq!(
        row_series,
        vec![
            ("BC".to_string(), 100.0),
            ("ON".to_string(), 90.0),
            ("PQ".to_string(), 25.0),
        ]
    );

    // End-to-end layout emits the chart cleanly without an empty-placeholder diagnostic.
    let doc = rendered(&report, &saved);
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.message.contains("no group series")),
        "crosstab chart should plot its series, diagnostics: {:?}",
        doc.diagnostics
    );
    let chart_texts: Vec<&str> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t)
                if t.source.as_ref().and_then(|s| s.object_name.as_deref()) == Some("Graph1") =>
            {
                Some(t.text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        chart_texts.contains(&"Sales by Product Type"),
        "chart title missing: {chart_texts:?}"
    );
    assert!(
        chart_texts.contains(&"Competition")
            && chart_texts.contains(&"Gloves")
            && chart_texts.contains(&"Helmets"),
        "chart category labels missing: {chart_texts:?}"
    );

    // Multi-measure disambiguation + fallback when `group_axis_title` is empty.
    let mut count_chart = (**chart_ref).clone();
    report.data_definition.field_definitions.push(FieldDef {
        kind: FieldKindData::Summary(SummaryField {
            operation: SummaryOperation::Count,
            summarized_field: "Orders.Order Amount".into(),
            ..Default::default()
        }),
        ..FieldDef::default()
    });
    count_chart.definition.group_axis_title.clear();
    count_chart.definition.data_axis_title = "Count of Order Amount".into();
    let count_series = crate::aggregate::crosstab_chart_series(
        &report,
        &ds,
        &formulas,
        &crate::Locale::default(),
        "ReportHeaderSection1",
        &count_chart,
    );
    assert_eq!(
        count_series,
        vec![
            ("Competition".to_string(), 2.0),
            ("Gloves".to_string(), 1.0),
            ("Helmets".to_string(), 1.0),
        ]
    );
}

/// A stacked 2-D bar chart with two category dimensions in `definition.category_refs` (and empty
/// top-level `category_refs` / `data_refs`) plots one stacked series per distinct secondary value
/// and legends those secondary series; a clustered bar chart with the same bindings stays on the
/// single-series primary-group path.
#[test]
fn stacked_second_group_bar_plots_secondary_series_while_clustered_stays_single_series() {
    use crate::layout;
    use rpt_model::{
        ChartGraphType, ChartObject, FieldDef, FieldKindData, Group, SummaryField, SummaryOperation,
    };

    let render_with_subtype = |graph_subtype: i32| -> (Vec<String>, usize) {
        let mut report = Report::default();
        report.print_options.content_width = Twips(12240);
        report.print_options.content_height = Twips(15840);
        let mut g1 = Group::default();
        g1.condition_field = "t.region".into();
        let mut g2 = Group::default();
        g2.condition_field = "t.kind".into();
        report.data_definition.groups = vec![g1, g2];
        let mut sum = FieldDef::default();
        sum.name = "Sum of t.amt".into();
        sum.value_type = FieldValueType::Number;
        sum.kind = FieldKindData::Summary(SummaryField {
            operation: SummaryOperation::Sum,
            summarized_field: "t.amt".into(),
            group_index: Some(0),
            ..Default::default()
        });
        report.data_definition.field_definitions = vec![sum];

        let mut cdef = ChartObject::default();
        cdef.definition.graph_type = ChartGraphType::Bar;
        cdef.definition.graph_subtype = graph_subtype;
        cdef.definition.legend_visible = true;
        cdef.definition.category_refs = vec!["{t.region}".into(), "{t.kind}".into()];
        cdef.definition.data_refs = vec!["Sum ({t.amt}, {t.kind})".into()];

        let mut chart = ReportObject::default();
        chart.name = "Graph1".into();
        chart.bounds = Rect {
            left: Twips(100),
            top: Twips(0),
            width: Twips(7000),
            height: Twips(4000),
        };
        chart.kind = ReportObjectKind::Chart(Box::new(cdef));
        report.report_definition.areas = vec![
            area(
                AreaSectionKind::ReportHeader,
                vec![section(
                    AreaSectionKind::ReportHeader,
                    "RH",
                    4000,
                    vec![chart],
                )],
            ),
            area(
                AreaSectionKind::Detail,
                vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
            ),
        ];
        let saved = saved_data(
            &[
                ("t.region", FieldValueType::String),
                ("t.kind", FieldValueType::String),
                ("t.amt", FieldValueType::Number),
            ],
            &[
                &["East", "Fuel", "10"],
                &["East", "Freight", "20"],
                &["West", "Fuel", "30"],
            ],
        );
        let src = SavedDataSource::new(&saved);
        let ds = build_dataset(&src, &report.data_definition);
        let formulas = rpt_data::compile_formulas(&report.data_definition);
        let doc = layout(&report, &ds, &formulas);
        let ops = &doc.pages[0].ops;
        let texts = ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        let rects = ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Rect(r) if r.fill.is_some()))
            .count();
        (texts, rects)
    };

    // Stacked (`graph_subtype == 1`): legends secondary series ("Freight", "Fuel") and draws
    // 2 series * 2 categories risers + 2 legend swatches = 6 Rect ops.
    let (stacked_texts, stacked_rects) = render_with_subtype(1);
    assert!(
        stacked_texts.contains(&"Freight".to_string())
            && stacked_texts.contains(&"Fuel".to_string()),
        "stacked second-group chart legends secondary series: {stacked_texts:?}"
    );
    assert_eq!(stacked_rects, 6, "2x2 stacked risers + 2 legend swatches");

    // Clustered (`graph_subtype == 0`): keeps single-series primary-group path (legends "East", "West").
    let (clustered_texts, _) = render_with_subtype(0);
    assert!(
        !clustered_texts.contains(&"Freight".to_string()),
        "clustered multi-group chart must stay single-series: {clustered_texts:?}"
    );
    assert_eq!(
        clustered_texts.iter().filter(|t| *t == "East").count(),
        2,
        "primary category East appears in axis and legend: {clustered_texts:?}"
    );
}

/// Proportional charts (`Pie`, `Doughnut`, `Funnel`) render per-entry percentages (or amounts)
/// and a bottom `Total:` row in their legend according to `ChartLegendLayout`.
#[test]
fn proportional_chart_legends_render_percentages_and_amounts() {
    use crate::chart::{legend_with_values, ChartStyle, LegendPosition as LP, LegendValues};
    let rect = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(7200),
        height: Twips(4000),
    };
    let series = vec![
        ("Air".to_string(), 9.0),
        ("Ocean".to_string(), 32.9),
        ("Rail".to_string(), 14.8),
        ("Road".to_string(), 43.3),
    ];

    let (pct_ops, _) = legend_with_values(
        ChartStyle::test(rect.height),
        rect,
        LP::Right,
        &series,
        true,
        LegendValues::Percentage,
        "S",
        "G",
    );
    let pct_texts: Vec<String> = pct_ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    for expected in [
        "Air", "9.0%", "Ocean", "32.9%", "Rail", "14.8%", "Road", "43.3%", "Total:", "100.0%",
    ] {
        assert!(
            pct_texts.iter().any(|t| t == expected),
            "percentage legend missing {expected:?}: {pct_texts:?}"
        );
    }

    let (amt_ops, _) = legend_with_values(
        ChartStyle::test(rect.height),
        rect,
        LP::Right,
        &series,
        true,
        LegendValues::Amount,
        "S",
        "G",
    );
    let amt_texts: Vec<String> = amt_ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        amt_texts.contains(&"Total:".to_string()) && amt_texts.contains(&"100".to_string()),
        "amount legend missing Total: 100: {amt_texts:?}"
    );
}

#[test]
fn scatter_bubble_and_gantt_render_category_legends_when_visible() {
    use rpt_model::{ChartGraphType as Gt, ChartLegendPosition as Lp, ChartObject};

    // Scatter & Bubble: 2 group categories ("East", "West") -> 2 legend swatches + labels when visible.
    for gt in [Gt::Scatter, Gt::Bubble] {
        let mut cdef = ChartObject::default();
        cdef.definition.graph_type = gt;
        cdef.definition.legend_position = Lp::Right;
        cdef.category_refs = vec!["t.region".into()];
        cdef.data_refs = if gt == Gt::Bubble {
            vec!["t.x".into(), "t.y".into(), "t.z".into()]
        } else {
            vec!["t.x".into(), "t.y".into()]
        };

        let make_report = |visible: bool| {
            let mut report = Report::default();
            report.print_options.content_width = Twips(12240);
            report.print_options.content_height = Twips(15840);
            report.data_definition.groups = vec![rpt_model::Group {
                condition_field: "t.region".into(),
                ..Default::default()
            }];
            let mut def = cdef.clone();
            def.definition.legend_visible = visible;
            let mut chart = ReportObject::default();
            chart.name = "Graph1".into();
            chart.bounds = Rect {
                left: Twips(100),
                top: Twips(0),
                width: Twips(7200),
                height: Twips(4320),
            };
            chart.kind = ReportObjectKind::Chart(Box::new(def));
            report.report_definition.areas = vec![
                area(
                    AreaSectionKind::ReportHeader,
                    vec![section(
                        AreaSectionKind::ReportHeader,
                        "RH",
                        4320,
                        vec![chart],
                    )],
                ),
                area(
                    AreaSectionKind::Detail,
                    vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
                ),
            ];
            report
        };

        let saved = saved_data(
            &[
                ("t.region", FieldValueType::String),
                ("t.x", FieldValueType::Number),
                ("t.y", FieldValueType::Number),
                ("t.z", FieldValueType::Number),
            ],
            &[&["East", "10", "20", "5"], &["West", "30", "40", "12"]],
        );

        let vis_doc = rendered(&make_report(true), &saved);
        let vis_texts: Vec<String> = vis_doc.pages[0]
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            vis_texts.iter().any(|t| t == "East") && vis_texts.iter().any(|t| t == "West"),
            "{gt:?} with legend_visible=true must legend its categories: {vis_texts:?}"
        );
        let swatches = vis_doc.pages[0]
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Rect(r) if r.bounds.width.0 == 150 && r.bounds.height.0 == 150))
            .count();
        assert_eq!(swatches, 2, "{gt:?} expected 2 legend swatches");

        let hid_doc = rendered(&make_report(false), &saved);
        let hid_swatches = hid_doc.pages[0]
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Rect(r) if r.bounds.width.0 == 150 && r.bounds.height.0 == 150))
            .count();
        assert_eq!(
            hid_swatches, 0,
            "{gt:?} with legend_visible=false draws no swatches"
        );
    }

    // Gantt: 2 records -> 2 swatch squares + bars when legend_visible=true.
    let mut gdef = ChartObject::default();
    gdef.data_refs = vec!["t.start".into(), "t.finish".into()];
    gdef.definition.graph_type = Gt::Gantt;
    gdef.definition.legend_visible = true;
    gdef.definition.legend_position = Lp::Right;
    let mut gchart = ReportObject::default();
    gchart.name = "Graph1".into();
    gchart.bounds = Rect {
        left: Twips(100),
        top: Twips(0),
        width: Twips(7200),
        height: Twips(4320),
    };
    gchart.kind = ReportObjectKind::Chart(Box::new(gdef));
    let mut greport = Report::default();
    greport.print_options.content_width = Twips(12240);
    greport.print_options.content_height = Twips(15840);
    greport.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4320,
                vec![gchart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
    ];
    let gsaved = saved_data(
        &[
            ("t.start", FieldValueType::Date),
            ("t.finish", FieldValueType::Date),
        ],
        &[&["2024-01-01", "2024-01-10"], &["2024-01-05", "2024-01-15"]],
    );
    let gdoc = rendered(&greport, &gsaved);
    let gswatches = gdoc.pages[0]
        .ops
        .iter()
        .filter(|op| matches!(op, DrawOp::Rect(r) if r.bounds.width.0 == 150 && r.bounds.height.0 == 150))
        .count();
    assert_eq!(
        gswatches, 2,
        "Gantt with legend_visible=true expected 2 legend swatches"
    );
}

/// A `Detail` ("For each record") Gantt chart placed inside a `GroupHeader` plots only the active
/// group's detail rows, labels each bar from `category_refs`, and expands Crystal's `"For @<field>"`
/// / `"For @@<formula>"` auto-subtitle to the current group key.
#[test]
fn group_header_gantt_scopes_to_group_rows_and_expands_auto_subtitle() {
    use rpt_model::{
        ChartGraphType as Gt, ChartLayoutType, ChartObject, FieldDef, FieldKindData, Formula,
        FormulaField, Group, ReportObjectKind,
    };

    let mut gdef = ChartObject::default();
    gdef.data_refs = vec!["t.start".into(), "t.finish".into()];
    gdef.category_refs = vec!["t.task".into()];
    gdef.definition.graph_type = Gt::Gantt;
    gdef.definition.layout_type = ChartLayoutType::Detail;
    gdef.definition.title = "Project Milestone Schedule".into();
    gdef.definition.subtitle = "For @@ProjectKey".into();
    gdef.definition.legend_visible = false;

    let mut gchart = ReportObject::default();
    gchart.name = "Graph1".into();
    gchart.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(12000),
        height: Twips(3200),
    };
    gchart.kind = ReportObjectKind::Chart(Box::new(gdef));

    let mut report = Report::default();
    report.print_options.content_width = Twips(14400);
    report.print_options.content_height = Twips(10800);
    report.data_definition.field_definitions.push(FieldDef {
        name: "ProjectKey".into(),
        long_name: Some("@ProjectKey".into()),
        kind: FieldKindData::Formula(FormulaField {
            text: Formula("{t.project}".into()),
            ..FormulaField::default()
        }),
        ..FieldDef::default()
    });
    let mut grp = Group::default();
    grp.condition_field = "@ProjectKey".into();
    report.data_definition.groups.push(grp);
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::GroupHeader,
            vec![section(
                AreaSectionKind::GroupHeader,
                "GH0",
                3400,
                vec![gchart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 0, vec![])],
        ),
    ];

    let saved = saved_data(
        &[
            ("t.project", FieldValueType::String),
            ("t.task", FieldValueType::String),
            ("t.start", FieldValueType::Date),
            ("t.finish", FieldValueType::Date),
        ],
        &[
            &["Alpha", "Permitting", "2024-01-01", "2024-02-01"],
            &["Alpha", "Foundation", "2024-02-02", "2024-03-01"],
            &["Beta", "Substation", "2024-04-01", "2024-05-01"],
        ],
    );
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

    assert!(
        !texts.iter().any(|t| t == "For @@ProjectKey"),
        "raw group subtitle placeholder should be expanded: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "For Alpha"),
        "missing expanded subtitle for Alpha: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "For Beta"),
        "missing expanded subtitle for Beta: {texts:?}"
    );
    // Each task label appears exactly once (only inside its own group's Gantt chart, never leaked
    // into the other group's chart).
    assert_eq!(texts.iter().filter(|t| *t == "Permitting").count(), 1);
    assert_eq!(texts.iter().filter(|t| *t == "Foundation").count(), 1);
    assert_eq!(texts.iter().filter(|t| *t == "Substation").count(), 1);
}

/// Geographic `MapObject` renders US states as a 50-state+DC choropleth tile map, Canadian
/// provinces as a 13-region tile map, and arbitrary regions as a ranked choropleth grid — with
/// zero `UnsupportedObject` diagnostics.
#[test]
fn map_object_renders_us_choropleth_and_generic_regions() {
    use rpt_model::{MapObject, ReportObjectKind};

    let mut map_obj = ReportObject::default();
    map_obj.name = "Map1".into();
    map_obj.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(8640),
        height: Twips(4320),
    };
    map_obj.kind = ReportObjectKind::Map(MapObject {
        geographic_field: "t.state".into(),
        data_refs: vec!["t.amount".into()],
        category_refs: vec!["t.state".into()],
        title: "Order Distribution for USA".into(),
        ..Default::default()
    });

    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportFooter,
            vec![section(
                AreaSectionKind::ReportFooter,
                "RF",
                4500,
                vec![map_obj.clone()],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 0, vec![])],
        ),
    ];

    let us_saved = saved_data(
        &[
            ("t.state", FieldValueType::String),
            ("t.amount", FieldValueType::Number),
        ],
        &[
            &["CA", "5000"],
            &["California", "2000"],
            &["TX", "3500"],
            &["NY", "1200"],
        ],
    );
    let doc = rendered(&report, &us_saved);
    assert!(
        !doc.diagnostics
            .iter()
            .any(|d| d.kind == rpt_pages::DiagnosticKind::UnsupportedObject),
        "expected no UnsupportedObject diagnostics for MapObject, got {:?}",
        doc.diagnostics
    );
    let texts: Vec<String> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "Order Distribution for USA"));
    for code in ["CA", "TX", "NY", "AK", "FL"] {
        assert!(
            texts.iter().any(|t| t == code),
            "expected US state tile {code} in {texts:?}"
        );
    }
    assert!(texts.iter().any(|t| t == "No data"));

    // Generic international regions use the ranked choropleth fallback.
    let intl_saved = saved_data(
        &[
            ("t.state", FieldValueType::String),
            ("t.amount", FieldValueType::Number),
        ],
        &[&["EMEA", "900"], &["APAC", "450"], &["LATAM", "200"]],
    );
    let intl_doc = rendered(&report, &intl_saved);
    assert!(
        !intl_doc
            .diagnostics
            .iter()
            .any(|d| d.kind == rpt_pages::DiagnosticKind::UnsupportedObject),
        "expected no UnsupportedObject diagnostics for generic MapObject, got {:?}",
        intl_doc.diagnostics
    );
    let intl_texts: Vec<String> = intl_doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    for region in ["EMEA", "APAC", "LATAM"] {
        assert!(
            intl_texts.iter().any(|t| t == region),
            "expected generic map region {region} in {intl_texts:?}"
        );
    }
}

/// Scatter charts handle negative X values (with a zero reference line) and explicit manual X-axis
/// ranges (`series_axis_auto_range = false`), while Gantt charts honor manual X-axis ranges
/// (`value_axis_auto_range = false`).
#[test]
fn scatter_negative_x_and_manual_axis_ranges() {
    use rpt_model::{ChartGraphType as Gt, ChartObject, ReportObjectKind};

    let mut sdef = ChartObject::default();
    sdef.data_refs = vec!["t.x".into(), "t.y".into()];
    sdef.definition.graph_type = Gt::Scatter;
    sdef.definition.legend_visible = false;
    let mut schart = ReportObject::default();
    schart.name = "ScatterNeg".into();
    schart.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(7200),
        height: Twips(4000),
    };
    schart.kind = ReportObjectKind::Chart(Box::new(sdef));

    let mut report = Report::default();
    report.print_options.content_width = Twips(12240);
    report.print_options.content_height = Twips(15840);
    report.report_definition.areas = vec![
        area(
            AreaSectionKind::ReportHeader,
            vec![section(
                AreaSectionKind::ReportHeader,
                "RH",
                4200,
                vec![schart],
            )],
        ),
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 0, vec![])],
        ),
    ];
    let saved = saved_data(
        &[
            ("t.x", FieldValueType::Number),
            ("t.y", FieldValueType::Number),
        ],
        &[&["-50", "10"], &["0", "25"], &["50", "40"]],
    );
    let doc = rendered(&report, &saved);
    let texts: Vec<String> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.starts_with('-')),
        "expected negative X tick labels in {texts:?}"
    );
    // Markers must sit at distinct horizontal positions (not clamped at 0).
    let marker_xs: std::collections::BTreeSet<i32> = doc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Polygon(p) => p.points.first().map(|pt| pt.x.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        marker_xs.len(),
        3,
        "expected 3 distinct X coordinates for -50, 0, +50; got {marker_xs:?}"
    );

    // Manual X range on Gantt chart (`value_axis_auto_range = false`).
    let mut gdef = ChartObject::default();
    gdef.data_refs = vec!["t.start".into(), "t.end".into()];
    gdef.definition.graph_type = Gt::Gantt;
    gdef.definition.legend_visible = false;
    gdef.definition.value_axis_auto_range = false;
    gdef.definition.value_axis_min = 0.0;
    gdef.definition.value_axis_max = 100.0;
    let mut gchart = ReportObject::default();
    gchart.name = "GanttManual".into();
    gchart.bounds = Rect {
        left: Twips(0),
        top: Twips(0),
        width: Twips(7200),
        height: Twips(3000),
    };
    gchart.kind = ReportObjectKind::Chart(Box::new(gdef));
    report.report_definition.areas[0].sections[0].objects = vec![gchart];
    let gsaved = saved_data(
        &[
            ("t.start", FieldValueType::Number),
            ("t.end", FieldValueType::Number),
        ],
        &[&["20", "60"]],
    );
    let gdoc = rendered(&report, &gsaved);
    let gtexts: Vec<String> = gdoc.pages[0]
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        gtexts.iter().any(|t| t == "0") && gtexts.iter().any(|t| t == "100"),
        "expected manual Gantt X ticks spanning 0..100, got {gtexts:?}"
    );
}

/// A cross-tab-bound chart whose `group_axis_title` encodes `"<category> & <series>"` binds to the
/// adjacent section's `CrossTabObject` (where Crystal inserts cross-tab charts directly above their
/// source cross-tab) and plots a multi-series grouped bar chart with per-series legend labels.
#[test]
fn crosstab_chart_subdivided_renders_multi_series_from_adjacent_section() {
    use rpt_model::{
        ChartLayoutType, ChartObject, CrossTabDimension, CrossTabObject, FieldDef, FieldKindData,
        SummaryField, SummaryOperation,
    };

    let mut report = Report::default();
    report.print_options.content_width = Twips(14400);
    report.print_options.content_height = Twips(10800);
    report.data_definition.field_definitions.push(FieldDef {
        kind: FieldKindData::Summary(SummaryField {
            operation: SummaryOperation::Sum,
            summarized_field: "t.amt".into(),
            ..Default::default()
        }),
        ..FieldDef::default()
    });

    // Earlier section holds an unrelated CrossTab1; Graph1 sits in RF_c right above CrossTab3 in RF_d.
    let mut ct1_obj = ReportObject::default();
    ct1_obj.name = "CrossTab1".into();
    ct1_obj.kind = ReportObjectKind::CrossTab(CrossTabObject {
        rows: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "t.other_row".into(),
                ..Default::default()
            },
        ],
        columns: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "t.other_col".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });

    let mut ct3_obj = ReportObject::default();
    ct3_obj.name = "CrossTab3".into();
    ct3_obj.kind = ReportObjectKind::CrossTab(CrossTabObject {
        rows: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "region.name".into(),
                ..Default::default()
            },
        ],
        columns: vec![
            CrossTabDimension::default(),
            CrossTabDimension {
                field_ref: "t.fy".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });

    let mut cdef = ChartObject::default();
    cdef.definition.layout_type = ChartLayoutType::CrossTab;
    cdef.definition.legend_visible = true;
    cdef.definition.title = "Sum of amt / fy & name".into();
    cdef.definition.group_axis_title = "fy & name".into();
    cdef.definition.data_axis_title = "Sum of amt".into();
    let mut chart_obj = ReportObject::default();
    chart_obj.name = "Graph1".into();
    chart_obj.bounds = Rect {
        left: Twips(100),
        top: Twips(100),
        width: Twips(7200),
        height: Twips(4320),
    };
    chart_obj.kind = ReportObjectKind::Chart(Box::new(cdef));

    report.report_definition.areas = vec![
        area(
            AreaSectionKind::Detail,
            vec![section(AreaSectionKind::Detail, "D", 240, vec![])],
        ),
        area(
            AreaSectionKind::ReportFooter,
            vec![
                section(AreaSectionKind::ReportFooter, "RF_a", 1000, vec![ct1_obj]),
                section(AreaSectionKind::ReportFooter, "RF_c", 4600, vec![chart_obj]),
                section(AreaSectionKind::ReportFooter, "RF_d", 1000, vec![ct3_obj]),
            ],
        ),
    ];

    let saved = saved_data(
        &[
            ("region.name", FieldValueType::String),
            ("t.fy", FieldValueType::String),
            ("t.amt", FieldValueType::Number),
        ],
        &[
            &["Asia Pacific", "FY 2022", "300"],
            &["Europe", "FY 2022", "100"],
            &["Asia Pacific", "FY 2023", "400"],
            &["Europe", "FY 2023", "150"],
        ],
    );

    let ds = ungrouped_dataset(&saved);
    let formulas = rpt_data::compile_formulas(&report.data_definition);
    let ReportObjectKind::Chart(ref chart_ref) =
        report.report_definition.areas[1].sections[1].objects[0].kind
    else {
        panic!("expected chart");
    };
    let (cats, series) = crate::aggregate::crosstab_chart_series_multi(
        &report,
        &ds,
        &formulas,
        &crate::Locale::default(),
        "RF_c",
        chart_ref,
    );
    assert_eq!(cats, vec!["FY 2022", "FY 2023"]);
    assert_eq!(
        series,
        vec![
            ("Asia Pacific".to_string(), vec![300.0, 400.0]),
            ("Europe".to_string(), vec![100.0, 150.0]),
        ]
    );

    // End-to-end layout emits both categories and both series labels in the legend.
    let doc = rendered(&report, &saved);
    let chart_texts: Vec<&str> = doc
        .pages
        .iter()
        .flat_map(|p| p.ops.iter())
        .filter_map(|op| match op {
            DrawOp::Text(t)
                if t.source.as_ref().and_then(|s| s.object_name.as_deref()) == Some("Graph1") =>
            {
                Some(t.text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        chart_texts.contains(&"FY 2022")
            && chart_texts.contains(&"FY 2023")
            && chart_texts.contains(&"Asia Pacific")
            && chart_texts.contains(&"Europe"),
        "expected categories + series legend entries, got {chart_texts:?}"
    );
}

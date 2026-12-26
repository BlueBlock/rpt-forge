//! Bidirectional round-trip and error-handling tests for `rpt-kdl`.
#![allow(missing_docs)]

use std::collections::HashMap;

use rpt_model::*;

fn roundtrip(report: &Report) -> Report {
    let kdl = rpt_kdl::to_kdl_string(report);
    let asset_map: HashMap<String, Vec<u8>> = rpt_kdl::assets(report)
        .into_iter()
        .map(|a| (a.path, a.bytes))
        .collect();
    let parsed = rpt_kdl::from_kdl_str_with_assets(&kdl, |p| asset_map.get(p).cloned())
        .unwrap_or_else(|e| panic!("failed to parse exported KDL: {e}\n{kdl}"));
    let kdl2 = rpt_kdl::to_kdl_string(&parsed);
    assert_eq!(kdl, kdl2, "KDL export must be idempotent across round-trip");
    parsed
}

#[test]
fn roundtrip_minimal_report() {
    let report = Report {
        version: 700,
        authoring_version: AuthoringVersion {
            major: 14,
            minor: 3,
            letter: 0,
        },
        ..Default::default()
    };
    let parsed = roundtrip(&report);
    assert_eq!(parsed.version, 700);
    assert_eq!(parsed.authoring_version, report.authoring_version);
}

#[test]
fn roundtrip_kitchen_sink_report() {
    let mut report = Report {
        version: 700,
        authoring_version: AuthoringVersion {
            major: 14,
            minor: 2,
            letter: b'a',
        },
        has_saved_data: true,
        summary_info: SummaryInfo {
            title: "Quarterly Grid Summary".into(),
            subject: "Telemetry".into(),
            author: "BlueBlock".into(),
            comments: "Multi-line\ncomment".into(),
            keywords: "grid,energy".into(),
            save_with_preview: true,
            ..Default::default()
        },
        print_options: PrintOptions {
            content_width: Twips(10800),
            content_height: Twips(14400),
            paper_orientation: PaperOrientation::Landscape,
            paper_size: PaperSize::PaperA4,
            paper_source: PaperSource::Upper,
            printer_duplex: PrinterDuplex::Horizontal,
            printer_name: "Virtual PDF".into(),
            driver_name: Some("winspool".into()),
            port_name: Some("LPT1:".into()),
            margins: PageMargins {
                left: Twips(720),
                right: Twips(720),
                top: Twips(720),
                bottom: Twips(720),
            },
            multi_column: Some(MultiColumn {
                columns: 2,
                column_width: Twips(5000),
                gap_h: Twips(240),
                gap_v: Twips(120),
                across_then_down: true,
            }),
            ..Default::default()
        },
        report_options: ReportOptions {
            save_data_with_report: true,
            convert_null_field_to_default: true,
            initial_data_context: Some("/region[West]".into()),
            ..Default::default()
        },
        database: Database {
            tables: vec![Table {
                name: "orders".into(),
                alias: "o".into(),
                class_name: Some("CrystalReports.Table".into()),
                qualified_name: Some("public.orders".into()),
                connection: ConnectionInfo {
                    user_name: Some("rpt".into()),
                    kind: ConnectionInfoKind::SQL,
                    attributes: vec![("Database".into(), "grid".into())],
                },
                data_fields: vec![DbFieldDef {
                    name: "amount".into(),
                    value_type: FieldValueType::Currency,
                    length: 8,
                    short_name: Some("amt".into()),
                    long_name: Some("Order Amount".into()),
                    description: Some("Total in USD".into()),
                }],
                command_text: Some("SELECT * FROM orders WHERE region = '{?Region}'".into()),
                parameters: vec![CommandParameter {
                    name: "Region".into(),
                    value_type: FieldValueType::String,
                }],
            }],
            links: vec![TableLink {
                join_kind: TableJoinKind::LeftOuter,
                operator: TableLinkOperator::Equal,
                source_table_alias: "o".into(),
                target_table_alias: "c".into(),
                source_fields: vec!["customer_id".into()],
                target_fields: vec!["id".into()],
            }],
        },
        ..Default::default()
    };

    // DataDefinition: formula, parameter, summary, running total, sql expr, special, group, sort,
    // variable, custom function, alert, prompt group.
    report.data_definition.record_selection = Some(Formula("{o.amount} > 0".into()));
    report.data_definition.group_selection =
        Some(Formula("Sum({o.amount}, {o.region}) > 100".into()));
    report.data_definition.field_definitions = vec![
        FieldDef {
            name: "NetTotal".into(),
            value_type: FieldValueType::Currency,
            kind: FieldKindData::Formula(FormulaField {
                text: Formula("local numbervar x := {o.amount};\nx * 1.05".into()),
                syntax: FormulaSyntax::Crystal,
                ..Default::default()
            }),
            ..Default::default()
        },
        FieldDef {
            name: "Region".into(),
            value_type: FieldValueType::String,
            kind: FieldKindData::Parameter(Box::new(ParameterField {
                value_kind: ParameterValueKind::StringParameter,
                discrete_or_range_kind: DiscreteOrRangeKind::DiscreteAndRangeValue,
                prompt_text: Some("Select Region".into()),
                allow_multiple_values: true,
                default_values: vec![ParameterValue {
                    value: "West".into(),
                    description: Some("Western Grid".into()),
                    range: Some(ParameterRange {
                        end_value: "West-Z".into(),
                        lower_bound: RangeBoundType::BoundInclusive,
                        upper_bound: RangeBoundType::BoundExclusive,
                    }),
                }],
                dynamic_lov: Some(DynamicLovBinding {
                    source_kind: LovSourceKind::Table,
                    source: "regions".into(),
                    value_field: "code".into(),
                    description_field: "name".into(),
                }),
                ..Default::default()
            })),
            ..Default::default()
        },
        FieldDef {
            name: "SumAmount".into(),
            value_type: FieldValueType::Currency,
            kind: FieldKindData::Summary(SummaryField {
                operation: SummaryOperation::Sum,
                summarized_field: "{o.amount}".into(),
                group_index: Some(0),
                is_percentage_summary: true,
                second_group_for_percentage: Some(1),
                ..Default::default()
            }),
            ..Default::default()
        },
        FieldDef {
            name: "RunningAmt".into(),
            value_type: FieldValueType::Currency,
            kind: FieldKindData::RunningTotal(RunningTotalField {
                operation: SummaryOperation::Sum,
                summarized_field: "{o.amount}".into(),
                evaluation: EvaluationConditionType::OnFormula,
                reset: ResetConditionType::OnChangeOfGroup,
                on_change_field: "{o.region}".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        FieldDef {
            name: "TaxSql".into(),
            value_type: FieldValueType::Number,
            kind: FieldKindData::SqlExpression(SqlExpressionField {
                text: "o.amount * 0.08".into(),
            }),
            ..Default::default()
        },
        FieldDef {
            name: "PageNofM".into(),
            value_type: FieldValueType::String,
            kind: FieldKindData::Special(SpecialField {
                special_type: SpecialFieldType::PageNofM,
            }),
            ..Default::default()
        },
    ];
    report.data_definition.groups.push(Group {
        condition_field: "{o.region}".into(),
        sort: Sort {
            field: "Sum({o.amount}, {o.region})".into(),
            direction: SortDirection::DescendingOrder,
            kind: SortKind::GroupSortField,
            topn: Some(TopBottomNSort {
                number_of_groups: 5,
                discard_others: false,
                not_in_topn_name: "Other Regions".into(),
                with_ties: true,
            }),
        },
        date_condition: Some(GroupCondition::Monthly),
        area_format: GroupAreaFormat {
            keep_group_together: true,
            repeat_group_header: true,
            visible_groups_per_page: 2,
        },
        hierarchical: vec![HierarchicalGroupValue {
            value_name: "Priority".into(),
            condition: "{o.region} = 'West'".into(),
        }],
        ..Default::default()
    });
    report.data_definition.record_sorts.push(Sort {
        field: "{o.amount}".into(),
        direction: SortDirection::DescendingOrder,
        kind: SortKind::RecordSortField,
        topn: None,
    });
    report
        .data_definition
        .formula_variables
        .push(FormulaVariable {
            name: "g_total".into(),
            value_type: FieldValueType::Currency,
            scope: FormulaVariableScope::Global,
        });
    report
        .data_definition
        .custom_functions
        .push(CustomFunction {
            name: "AddTax".into(),
            syntax: FormulaSyntax::Crystal,
            text: "Function (numberVar x)\n  x * 1.08".into(),
        });
    report.data_definition.alerts.push(ReportAlert {
        name: "HighLoad".into(),
        condition: Formula("{o.amount} > 10000".into()),
        condition_syntax: FormulaSyntax::Crystal,
        message_formula: Some(Formula("'Over threshold'".into())),
        message_syntax: FormulaSyntax::Basic,
    });
    report.data_definition.prompt_groups.push(PromptGroup {
        id: "pg-1".into(),
        name: "RegionGroup".into(),
        description: Some("Cascading region filter".into()),
        hidden: false,
        prompts: vec![PromptDefinition {
            name: "Region".into(),
            value_kind: ParameterValueKind::StringParameter,
            allow_discrete_values: true,
            value_required: true,
            ..Default::default()
        }],
    });

    // Layout with custom area name + multiple object types + picture assets + subreport.
    let bmp_bytes = b"BM\x1e\x00\x00\x00\x00\x00\x00\x00\x1a\x00\x00\x00\x0c\x00\x00\x00\x01\x00\x01\x00\x01\x00\x18\x00\x00\x00\xff\x00".to_vec();
    let mut detail_section = Section {
        kind: AreaSectionKind::Detail,
        name: "Section3".into(),
        height: Twips(480),
        width: Twips(10800),
        format: SectionFormat {
            suppress_if_blank: true,
            background_color: Some(Color {
                r: 0xf4,
                g: 0xf6,
                b: 0xf8,
                a: 255,
            }),
            ..Default::default()
        },
        condition_formulas: vec![("Suppress".into(), "{o.amount} = 0".into())],
        objects: vec![
            ReportObject {
                name: "AmountField".into(),
                bounds: Rect {
                    left: Twips(120),
                    top: Twips(60),
                    width: Twips(1440),
                    height: Twips(240),
                },
                border: Border {
                    bottom: LineStyle::SingleLine,
                    border_color: Some(Color {
                        r: 0x33,
                        g: 0x44,
                        b: 0x55,
                        a: 0x80,
                    }),
                    ..Default::default()
                },
                format: ObjectFormat {
                    horizontal_alignment: Alignment::RightAlign,
                    text_rotation: TextRotationAngle::Rotate90,
                    suppress: Conditioned {
                        value: false,
                        formula: Some(Formula("{o.amount} < 0".into())),
                    },
                    hyperlink: Some(Hyperlink {
                        text: "https://example.invalid".into(),
                        kind: HyperlinkType::Website,
                    }),
                    ..Default::default()
                },
                kind: ReportObjectKind::Field(Box::new(FieldObject {
                    data_source: "{o.amount}".into(),
                    ref_kind: FieldRefKind::DatabaseField,
                    value_type: FieldValueType::Currency,
                    font_color: FontColor {
                        color: Color {
                            r: 0x10,
                            g: 0x20,
                            b: 0x30,
                            a: 255,
                        },
                        font: Font {
                            name: "Arial".into(),
                            size_pt: 10.5,
                            bold: true,
                            ..Default::default()
                        },
                        condition_formulas: vec![],
                    },
                    format: Some(FieldFormat {
                        numeric: NumericFieldFormat {
                            decimal_places: 2,
                            thousands_separator: false,
                            currency_symbol: CurrencySymbolFormat::FloatingSymbol,
                            currency_symbol_text: "$".into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    highlights: vec![HighlightCondition {
                        operator: HighlightOperator::GreaterThan,
                        value1: "500".into(),
                        value2: String::new(),
                        font_color: Some(Color {
                            r: 0xcc,
                            g: 0,
                            b: 0,
                            a: 255,
                        }),
                        background_color: None,
                        border_style: LineStyle::SingleLine,
                    }],
                    ..Default::default()
                })),
                ..Default::default()
            },
            ReportObject {
                name: "Logo".into(),
                bounds: Rect {
                    left: Twips(2000),
                    top: Twips(0),
                    width: Twips(720),
                    height: Twips(720),
                },
                kind: ReportObjectKind::Picture(PictureObject {
                    picture_type: PictureType::Bitmap,
                    data: bmp_bytes.clone(),
                    ole_ordinal: Some(1),
                    crop_left: Twips(10),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ReportObject {
                name: "Divider".into(),
                bounds: Rect {
                    left: Twips(0),
                    top: Twips(400),
                    width: Twips(10000),
                    height: Twips(0),
                },
                kind: ReportObjectKind::Line(LineShape {
                    shape: DrawingShape {
                        right: Twips(10000),
                        bottom: Twips(400),
                        line_thickness: Twips(20),
                        extend_to_bottom_of_section: false,
                        end_section_index: 3,
                    },
                }),
                ..Default::default()
            },
            ReportObject {
                name: "DeferredObj".into(),
                bounds: Rect {
                    left: Twips(0),
                    top: Twips(0),
                    width: Twips(100),
                    height: Twips(100),
                },
                kind: ReportObjectKind::Deferred(0x9999),
                ..Default::default()
            },
        ],
    };
    detail_section.objects.push(ReportObject {
        name: "MixedText".into(),
        bounds: Rect {
            left: Twips(3000),
            top: Twips(60),
            width: Twips(2880),
            height: Twips(240),
        },
        kind: ReportObjectKind::Text(TextObject {
            text: "Region: ".into(),
            display: "Region: {o.region}".into(),
            paragraphs: vec![Paragraph {
                runs: vec![
                    TextRun {
                        text: "Region: ".into(),
                        font: None,
                        field_ref: None,
                        character_spacing: Twips(0),
                        format: None,
                    },
                    TextRun {
                        text: "{o.region}".into(),
                        font: Some(Font {
                            name: "Arial".into(),
                            size_pt: 10.0,
                            bold: true,
                            ..Default::default()
                        }),
                        field_ref: Some("{o.region}".into()),
                        character_spacing: Twips(15),
                        format: None,
                    },
                ],
                ..Default::default()
            }],
            embedded_fields: vec!["{o.region}".into()],
            ..Default::default()
        }),
        ..Default::default()
    });

    report.report_definition.areas.push(Area {
        kind: AreaSectionKind::Detail,
        name: "Area3".into(),
        sections: vec![detail_section],
        ..Default::default()
    });
    report.embeds.push(Embed {
        name: "Embedding 1".into(),
        size: 128,
        md5_hash: "d41d8cd98f00b204e9800998ecf8427e".into(),
    });

    // Subreport with its own picture asset to verify `sub-1/` asset scoping.
    let mut sub_report = Report {
        version: 700,
        ..Default::default()
    };
    sub_report.report_definition.areas.push(Area {
        kind: AreaSectionKind::ReportHeader,
        name: "Report Header".into(),
        sections: vec![Section {
            kind: AreaSectionKind::ReportHeader,
            name: "RH".into(),
            objects: vec![ReportObject {
                name: "SubLogo".into(),
                kind: ReportObjectKind::Picture(PictureObject {
                    picture_type: PictureType::Bitmap,
                    data: bmp_bytes.clone(),
                    ole_ordinal: Some(2),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    });
    report.subreports.push(Subreport {
        name: "SubDetails".into(),
        report: Box::new(sub_report),
        links: vec![SubreportLink {
            main_report_field: "{o.id}".into(),
            subreport_field: "{sub.order_id}".into(),
            linked_parameter: Some("{?Pm-o.id}".into()),
        }],
    });

    let parsed = roundtrip(&report);
    assert_eq!(parsed.summary_info.title, "Quarterly Grid Summary");
    assert_eq!(parsed.print_options.paper_size, PaperSize::PaperA4);
    assert_eq!(parsed.database.tables.len(), 1);
    assert_eq!(parsed.database.tables[0].alias, "o");
    assert_eq!(parsed.data_definition.field_definitions.len(), 6);
    assert_eq!(parsed.data_definition.groups.len(), 1);
    assert_eq!(
        parsed.report_definition.areas[0].kind,
        AreaSectionKind::Detail
    );
    assert_eq!(parsed.report_definition.areas[0].name, "Area3");

    // Verify picture bytes hydrated in both main report and subreport.
    let main_logo = parsed
        .objects()
        .find(|o| o.name == "Logo")
        .expect("main Logo");
    if let ReportObjectKind::Picture(p) = &main_logo.kind {
        assert_eq!(p.data, bmp_bytes);
    } else {
        panic!("expected picture");
    }
    let sub_logo = parsed.subreports[0]
        .report
        .objects()
        .find(|o| o.name == "SubLogo")
        .expect("sub SubLogo");
    if let ReportObjectKind::Picture(p) = &sub_logo.kind {
        assert_eq!(p.data, bmp_bytes);
    } else {
        panic!("expected picture in subreport");
    }
}

#[test]
fn parse_errors_are_structured() {
    assert!(matches!(
        rpt_kdl::from_kdl_str("not valid { kdl"),
        Err(rpt_kdl::Error::Syntax(_))
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str("page"),
        Err(rpt_kdl::Error::UnexpectedNode { .. })
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str(""),
        Err(rpt_kdl::Error::MissingNode { .. })
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str("report authored-by=\"bad\" { page; layout }"),
        Err(rpt_kdl::Error::InvalidVersion { .. })
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str("report { page orientation=\"diagonal\"; layout }"),
        Err(rpt_kdl::Error::UnknownEnum { .. })
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str(
            "report { page; layout { area Details { section S { field F x=0 y=0 w=10 h=10 src=\"{a.b}\" { border color=\"not-a-color\" } } } } }"
        ),
        Err(rpt_kdl::Error::InvalidColor { .. })
    ));
}

#[test]
fn roundtrip_stage1b_render_fidelity_fields() {
    let mut report = Report {
        version: 700,
        summary_info: SummaryInfo {
            created: Some(129_952_224_000_000_000),
            last_saved: Some(129_953_088_000_000_000),
            ..Default::default()
        },
        ..Default::default()
    };

    // Formula with non-default null_treatment.
    report.data_definition.field_definitions.push(FieldDef {
        name: "SafeRatio".into(),
        value_type: FieldValueType::Number,
        kind: FieldKindData::Formula(FormulaField {
            text: Formula("{t.a} / {t.b}".into()),
            syntax: FormulaSyntax::Crystal,
            null_treatment: FormulaNullTreatment::DefaultValue,
            ..Default::default()
        }),
        ..Default::default()
    });

    // Group with hierarchical_options.
    report.data_definition.groups.push(Group {
        condition_field: "{emp.id}".into(),
        sort: Sort {
            field: "{emp.id}".into(),
            direction: SortDirection::AscendingOrder,
            kind: SortKind::GroupSortField,
            topn: None,
        },
        hierarchical_options: Some(HierarchicalGroupOptions {
            enabled: true,
            parent_id_field: "emp.manager_id".into(),
            instance_id_field: "emp.id".into(),
            group_indent: Twips(360),
        }),
        ..Default::default()
    });

    // String field with custom exact line spacing.
    let string_field = ReportObject {
        name: "NotesField".into(),
        bounds: Rect {
            left: Twips(0),
            top: Twips(0),
            width: Twips(2880),
            height: Twips(360),
        },
        kind: ReportObjectKind::Field(Box::new(FieldObject {
            data_source: "{emp.notes}".into(),
            ref_kind: FieldRefKind::DatabaseField,
            value_type: FieldValueType::String,
            format: Some(FieldFormat {
                string: StringFieldFormat {
                    enable_word_wrap: true,
                    indent: IndentAndSpacingFormat {
                        left_indent: Twips(120),
                        right_indent: Twips(60),
                        first_line_indent: Twips(240),
                        line_spacing: LineSpacing {
                            spacing_type: LineSpacingType::Exact,
                            raw: 280,
                        },
                    },
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        })),
        ..Default::default()
    };

    // Text object with per-paragraph alignment, indent, multiple line spacing, and embedded
    // field run carrying its own FieldFormat.
    let rich_text = ReportObject {
        name: "SummaryText".into(),
        bounds: Rect {
            left: Twips(0),
            top: Twips(400),
            width: Twips(5760),
            height: Twips(720),
        },
        kind: ReportObjectKind::Text(TextObject {
            display: "Total: {emp.salary}".into(),
            paragraphs: vec![Paragraph {
                runs: vec![
                    TextRun {
                        text: "Total: ".into(),
                        ..Default::default()
                    },
                    TextRun {
                        text: "{emp.salary}".into(),
                        field_ref: Some("{emp.salary}".into()),
                        format: Some(FieldFormat {
                            common: CommonFieldFormat {
                                suppress_if_duplicated: true,
                                use_system_defaults: false,
                            },
                            numeric: NumericFieldFormat {
                                decimal_places: 2,
                                currency_symbol: CurrencySymbolFormat::FloatingSymbol,
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ],
                indent: IndentAndSpacingFormat {
                    left_indent: Twips(180),
                    right_indent: Twips(90),
                    first_line_indent: Twips(-180),
                    line_spacing: LineSpacing {
                        spacing_type: LineSpacingType::Multiple,
                        raw: 0x0001_8000, // 1.5x
                    },
                },
                horizontal_alignment: Alignment::Justified,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };

    // Chart exercising extended styling, axes, definition refs, and per-element fonts.
    let chart = ReportObject {
        name: "RevenueChart".into(),
        bounds: Rect {
            left: Twips(0),
            top: Twips(1200),
            width: Twips(7200),
            height: Twips(4320),
        },
        kind: ReportObjectKind::Chart(Box::new(ChartObject {
            data_refs: vec!["Sum({emp.salary})".into()],
            category_refs: vec!["{emp.dept}".into()],
            definition: ChartDefinition {
                layout_type: ChartLayoutType::Group,
                graph_type: ChartGraphType::Bar,
                graph_subtype: 3,
                title: "Revenue by Dept".into(),
                legend_visible: true,
                legend_position: ChartLegendPosition::BottomCenter,
                is_vertical_bar: true,
                bar_size: ChartBarSize::Small,
                pie_size: ChartPieSize::Average,
                slice_detachment: ChartSliceDetachment::LargestSlice,
                marker_size: ChartMarkerSize::Large,
                marker_shape: ChartMarkerShape::Diamond,
                chart_color: ChartColorMode::BlackAndWhite,
                data_point: ChartDataPoint::ShowLabel,
                data_value_number_format: ChartNumberFormat::CurrencyTwoDecimal,
                legend_layout: ChartLegendLayout::Amount,
                group_axis_gridlines: ChartGridType::Major,
                series_axis_gridlines: ChartGridType::Minor,
                value_axis_gridlines: ChartGridType::Both,
                value_axis2_gridlines: ChartGridType::Major,
                value_axis_min: -10.5,
                value_axis_max: 250.25,
                value_axis2_min: 0.0,
                value_axis2_max: 100.0,
                series_axis_min: 1.0,
                series_axis_max: 5.0,
                value_axis_number_format: ChartNumberFormat::CurrencyNoDecimal,
                value_axis2_number_format: ChartNumberFormat::PercentOneDecimal,
                series_axis_number_format: ChartNumberFormat::OneDecimal,
                value_axis_auto_range: true,
                value_axis2_auto_range: false,
                series_axis_auto_range: true,
                value_axis_auto_scale: true,
                value_axis2_auto_scale: true,
                series_axis_auto_scale: false,
                value_axis_division_method: ChartDivisionMethod::Manual,
                value_axis2_division_method: ChartDivisionMethod::Automatic,
                series_axis_division_method: ChartDivisionMethod::Manual,
                value_axis_divisions: 5,
                value_axis2_divisions: 0,
                series_axis_divisions: 3,
                data_labels_show_value: true,
                data_refs: vec!["Sum ({emp.salary}, {emp.dept})".into()],
                category_refs: vec!["{emp.dept}".into()],
                element_fonts: vec![
                    ChartElementFont {
                        name: "Georgia".into(),
                        is_default: false,
                        weight: 700,
                        italic: true,
                    },
                    ChartElementFont {
                        name: "Arial".into(),
                        is_default: true,
                        weight: 400,
                        italic: false,
                    },
                ],
                ..Default::default()
            },
        })),
        ..Default::default()
    };

    // Cross-tab with dimension date period and non-default grid_format cells.
    let mut cells = vec![CrossTabCellFormat::default(); 20];
    cells[2] = CrossTabCellFormat {
        flags: 0x10,
        background_color: Some(Color {
            r: 0xEE,
            g: 0xF4,
            b: 0xFF,
            a: 255,
        }),
        enabled: true,
    };
    let crosstab = ReportObject {
        name: "RegionMatrix".into(),
        bounds: Rect {
            left: Twips(0),
            top: Twips(5600),
            width: Twips(7200),
            height: Twips(2400),
        },
        kind: ReportObjectKind::CrossTab(CrossTabObject {
            rows: vec![CrossTabDimension {
                field_ref: "{emp.dept}".into(),
                suppress_subtotal: false,
                suppress_label: false,
                period: None,
            }],
            columns: vec![CrossTabDimension {
                field_ref: "{emp.hire_date}".into(),
                suppress_subtotal: true,
                suppress_label: false,
                period: Some(GroupCondition::Quarterly),
            }],
            grid_format: CrossTabGridFormat {
                cell_count: 20,
                style: CrossTabGridOptions {
                    show_grid: true,
                    row_grand_total_color: Some(Color {
                        r: 0xDD,
                        g: 0xDD,
                        b: 0xDD,
                        a: 255,
                    }),
                    ..Default::default()
                },
                cells,
            },
            options: CrossTabGridOptions {
                show_grid: true,
                ..Default::default()
            },
            ..Default::default()
        }),
        ..Default::default()
    };

    report.report_definition.areas.push(Area {
        kind: AreaSectionKind::Detail,
        name: "Details".into(),
        sections: vec![Section {
            kind: AreaSectionKind::Detail,
            name: "DetailSection1".into(),
            height: Twips(8400),
            objects: vec![string_field, rich_text, chart, crosstab],
            ..Default::default()
        }],
        ..Default::default()
    });

    let parsed = roundtrip(&report);

    // 0. SummaryInfo FILETIME timestamps (FileCreationDate / ModificationDate).
    assert_eq!(parsed.summary_info.created, Some(129_952_224_000_000_000));
    assert_eq!(
        parsed.summary_info.last_saved,
        Some(129_953_088_000_000_000)
    );

    // 1. Formula null_treatment.
    match &parsed.data_definition.field_definitions[0].kind {
        FieldKindData::Formula(ff) => {
            assert_eq!(ff.null_treatment, FormulaNullTreatment::DefaultValue);
        }
        other => panic!("expected formula, got {other:?}"),
    }

    // 2. Group hierarchical_options.
    assert_eq!(
        parsed.data_definition.groups[0].hierarchical_options,
        report.data_definition.groups[0].hierarchical_options
    );

    // 3. String field exact line spacing.
    let parsed_objs = &parsed.report_definition.areas[0].sections[0].objects;
    if let ReportObjectKind::Field(f) = &parsed_objs[0].kind {
        assert_eq!(
            f.format.as_ref().unwrap().string.indent.line_spacing,
            LineSpacing {
                spacing_type: LineSpacingType::Exact,
                raw: 280,
            }
        );
    } else {
        panic!("expected string field");
    }

    // 4. Paragraph indent, alignment, multiple line spacing, and embedded TextRun format.
    if let ReportObjectKind::Text(t) = &parsed_objs[1].kind {
        assert_eq!(t.paragraphs.len(), 1);
        assert_eq!(t.paragraphs[0].horizontal_alignment, Alignment::Justified);
        assert_eq!(t.paragraphs[0].indent.left_indent, Twips(180));
        assert_eq!(t.paragraphs[0].indent.first_line_indent, Twips(-180));
        assert_eq!(
            t.paragraphs[0].indent.line_spacing,
            LineSpacing {
                spacing_type: LineSpacingType::Multiple,
                raw: 0x0001_8000,
            }
        );
        let run_fmt = t.paragraphs[0].runs[1].format.as_ref().expect("run format");
        assert!(run_fmt.common.suppress_if_duplicated);
        assert_eq!(run_fmt.numeric.decimal_places, 2);
        assert_eq!(
            run_fmt.numeric.currency_symbol,
            CurrencySymbolFormat::FloatingSymbol
        );
    } else {
        panic!("expected text object");
    }

    // 5. Full ChartDefinition equality.
    if let (ReportObjectKind::Chart(orig_c), ReportObjectKind::Chart(parsed_c)) = (
        &report.report_definition.areas[0].sections[0].objects[2].kind,
        &parsed_objs[2].kind,
    ) {
        assert_eq!(parsed_c.definition, orig_c.definition);
    } else {
        panic!("expected chart object");
    }

    // 6. CrossTab dimension period and grid_format.
    if let (ReportObjectKind::CrossTab(orig_ct), ReportObjectKind::CrossTab(parsed_ct)) = (
        &report.report_definition.areas[0].sections[0].objects[3].kind,
        &parsed_objs[3].kind,
    ) {
        assert_eq!(parsed_ct.columns[0].period, Some(GroupCondition::Quarterly));
        assert_eq!(parsed_ct.grid_format, orig_ct.grid_format);
    } else {
        panic!("expected crosstab object");
    }
}

#[test]
fn assets_dir_isolates_sibling_reports_and_preserves_legacy_resolution() {
    let bmp_a = b"BM\x1e\x00\x00\x00\x00\x00\x00\x00\x1a\x00\x00\x00\x0c\x00\x00\x00\x01\x00\x01\x00\x01\x00\x18\x00\xaa\x00\x00\x00".to_vec();
    let bmp_b = b"BM\x1e\x00\x00\x00\x00\x00\x00\x00\x1a\x00\x00\x00\x0c\x00\x00\x00\x01\x00\x01\x00\x01\x00\x18\x00\x00\xbb\x00\x00".to_vec();
    let sub_a = b"BM\x1e\x00\x00\x00\x00\x00\x00\x00\x1a\x00\x00\x00\x0c\x00\x00\x00\x01\x00\x01\x00\x01\x00\x18\x00\x00\x00\xcc\x00".to_vec();
    let sub_b = b"BM\x1e\x00\x00\x00\x00\x00\x00\x00\x1a\x00\x00\x00\x0c\x00\x00\x00\x01\x00\x01\x00\x01\x00\x18\x00\xdd\xdd\xdd\x00".to_vec();

    let make_report = |main_bytes: Vec<u8>, sub_bytes: Vec<u8>| {
        let mut r = Report {
            version: 700,
            ..Default::default()
        };
        r.report_definition.areas.push(Area {
            kind: AreaSectionKind::ReportHeader,
            name: "Report Header".into(),
            sections: vec![Section {
                kind: AreaSectionKind::ReportHeader,
                name: "RH".into(),
                objects: vec![ReportObject {
                    name: "Logo".into(),
                    kind: ReportObjectKind::Picture(PictureObject {
                        picture_type: PictureType::Bitmap,
                        data: main_bytes,
                        ole_ordinal: Some(1),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut sub = Report {
            version: 700,
            ..Default::default()
        };
        sub.report_definition.areas.push(Area {
            kind: AreaSectionKind::ReportHeader,
            name: "Report Header".into(),
            sections: vec![Section {
                kind: AreaSectionKind::ReportHeader,
                name: "SubRH".into(),
                objects: vec![ReportObject {
                    name: "SubLogo".into(),
                    kind: ReportObjectKind::Picture(PictureObject {
                        picture_type: PictureType::Bitmap,
                        data: sub_bytes,
                        ole_ordinal: Some(1),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        r.subreports.push(Subreport {
            name: "Child".into(),
            report: Box::new(sub),
            links: vec![],
        });
        r
    };

    let rep_a = make_report(bmp_a.clone(), sub_a.clone());
    let rep_b = make_report(bmp_b.clone(), sub_b.clone());

    let dir_a = rpt_kdl::default_assets_dir("out/invoice.rpt.kdl");
    let dir_b = rpt_kdl::default_assets_dir("out/statement.rpt.kdl");
    assert_eq!(dir_a, "invoice.assets");
    assert_eq!(dir_b, "statement.assets");
    assert_eq!(rpt_kdl::default_assets_dir("legacy.kdl"), "legacy.assets");

    let kdl_a = rpt_kdl::to_kdl_string_with_assets_dir(&rep_a, Some(&dir_a)).unwrap();
    let kdl_b = rpt_kdl::to_kdl_string_with_assets_dir(&rep_b, Some(&dir_b)).unwrap();
    let doc_a = kdl::KdlDocument::parse(&kdl_a).unwrap();
    let doc_b = kdl::KdlDocument::parse(&kdl_b).unwrap();
    assert_eq!(
        doc_a.nodes()[0]
            .get("assets-dir")
            .and_then(|v| v.as_string()),
        Some("invoice.assets")
    );
    assert_eq!(
        doc_b.nodes()[0]
            .get("assets-dir")
            .and_then(|v| v.as_string()),
        Some("statement.assets")
    );

    // Store both reports' sidecars in one shared virtual directory — zero key collisions.
    let mut shared_dir: HashMap<String, Vec<u8>> = HashMap::new();
    for asset in rpt_kdl::assets_with_dir(&rep_a, Some(&dir_a)).unwrap() {
        assert!(shared_dir.insert(asset.path, asset.bytes).is_none());
    }
    for asset in rpt_kdl::assets_with_dir(&rep_b, Some(&dir_b)).unwrap() {
        assert!(shared_dir.insert(asset.path, asset.bytes).is_none());
    }
    assert!(shared_dir.contains_key("invoice.assets/embed-1.bmp"));
    assert!(shared_dir.contains_key("invoice.assets/sub-1/embed-1.bmp"));
    assert!(shared_dir.contains_key("statement.assets/embed-1.bmp"));
    assert!(shared_dir.contains_key("statement.assets/sub-1/embed-1.bmp"));

    let parsed_a =
        rpt_kdl::from_kdl_str_with_assets(&kdl_a, |p| shared_dir.get(p).cloned()).unwrap();
    let parsed_b =
        rpt_kdl::from_kdl_str_with_assets(&kdl_b, |p| shared_dir.get(p).cloned()).unwrap();
    assert_eq!(rpt_kdl::assets(&parsed_a), rpt_kdl::assets(&rep_a));
    assert_eq!(rpt_kdl::assets(&parsed_b), rpt_kdl::assets(&rep_b));

    // Legacy KDL without `assets-dir` continues to resolve directly relative to the KDL dir.
    let legacy_kdl = rpt_kdl::to_kdl_string(&rep_a);
    assert!(!legacy_kdl.contains("assets-dir"));
    let legacy_assets: HashMap<String, Vec<u8>> = rpt_kdl::assets(&rep_a)
        .into_iter()
        .map(|a| (a.path, a.bytes))
        .collect();
    let legacy_parsed =
        rpt_kdl::from_kdl_str_with_assets(&legacy_kdl, |p| legacy_assets.get(p).cloned()).unwrap();
    assert_eq!(rpt_kdl::assets(&legacy_parsed), rpt_kdl::assets(&rep_a));
}

#[test]
fn unsafe_asset_paths_are_rejected() {
    let report = Report::default();
    for bad in [
        "../escape",
        "foo/../bar",
        "/etc/passwd",
        "C:/Windows",
        "sub\\dir",
        "a//b",
        ".",
    ] {
        assert!(
            matches!(
                rpt_kdl::to_kdl_string_with_assets_dir(&report, Some(bad)),
                Err(rpt_kdl::Error::InvalidValue { .. })
            ),
            "expected export to reject unsafe assets-dir `{bad}`"
        );
        assert!(
            matches!(
                rpt_kdl::assets_with_dir(&report, Some(bad)),
                Err(rpt_kdl::Error::InvalidValue { .. })
            ),
            "expected assets_with_dir to reject unsafe assets-dir `{bad}`"
        );
    }

    // Parse-time rejection on root `assets-dir` and picture `source`.
    assert!(matches!(
        rpt_kdl::from_kdl_str("report assets-dir=\"../escape\" { page; layout }"),
        Err(rpt_kdl::Error::InvalidValue { .. })
    ));
    assert!(matches!(
        rpt_kdl::from_kdl_str(
            "report { page; layout { area Details { section S { picture P x=0 y=0 w=10 h=10 source=\"../secret.bmp\" } } } }"
        ),
        Err(rpt_kdl::Error::InvalidValue { .. })
    ));
}

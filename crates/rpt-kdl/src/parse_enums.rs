//! KDL value → `rpt_model` enum parsers (the exact inverse of [`crate::enums`]).
//!
//! Every `sdk_enum!` parser accepts the kebab-case string tokens emitted by [`crate::enums`] as
//! well as bare integers for `Other(i32)` / `Code(i32)` variants, so unmapped engine ordinals
//! round-trip losslessly.

use kdl::{KdlNode, KdlValue};
use rpt_model::{
    AMPMFormat, Alignment, AreaSectionKind, BooleanOutputType, CalendarType, ChartBarSize,
    ChartCategoryPeriod, ChartColorMode, ChartDataPoint, ChartDivisionMethod, ChartGraphType,
    ChartGridType, ChartLayoutType, ChartLegendLayout, ChartLegendPosition, ChartMarkerShape,
    ChartMarkerSize, ChartNumberFormat, ChartPieSize, ChartSliceDetachment, ChartViewAngle,
    ConnectionInfoKind, CurrencyPosition, CurrencySymbolFormat, DateOrder, DateSystemDefaultType,
    DateTimeOrder, DayFormat, DayOfWeekEnclosure, DayOfWeekFormat, DayOfWeekPosition,
    DiscreteOrRangeKind, EraFormat, EvaluationConditionType, FieldRefKind, FieldValueType,
    FormulaNullTreatment, FormulaSyntax, FormulaVariableScope, HighlightOperator, HourFormat,
    HyperlinkType, LineSpacingType, LineStyle, LovSourceKind, MinuteFormat, MonthFormat,
    NegativeFormat, PaperOrientation, PaperSize, PaperSource, ParameterDisplayType,
    ParameterSortOrder, ParameterType, ParameterValueKind, PictureType, PrinterDuplex,
    RangeBoundType, ReadingOrder, ReportKind, ReportStyle, ResetConditionType, RoundingFormat,
    SecondFormat, SortDirection, SpecialFieldType, SummaryOperation, TableJoinKind,
    TableLinkOperator, TextFormat, TimeBase, VerticalAlignment, YearFormat,
};

use crate::error::Error;
use crate::parse_util::val_to_int;

/// Parse an enum that carries an `Other(i32)` / `Code(i32)` integer fallback.
fn parse_with_raw<T>(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
    enum_name: &'static str,
    from_str: fn(&str) -> Option<T>,
    from_raw: fn(i32) -> T,
) -> Result<T, Error> {
    match val {
        KdlValue::String(s) => from_str(s).ok_or_else(|| Error::UnknownEnum {
            node: node.name().value().to_string(),
            key: key.to_string(),
            enum_name,
            value: s.clone(),
        }),
        KdlValue::Integer(_) => Ok(from_raw(val_to_int::<i32>(node, key, val, "i32")?)),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: enum_name,
            found: other.to_string(),
        }),
    }
}

/// Parse an enum that carries an `Other(u8)` integer fallback.
fn parse_with_raw_u8<T>(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
    enum_name: &'static str,
    from_str: fn(&str) -> Option<T>,
    from_raw: fn(u8) -> T,
) -> Result<T, Error> {
    match val {
        KdlValue::String(s) => from_str(s).ok_or_else(|| Error::UnknownEnum {
            node: node.name().value().to_string(),
            key: key.to_string(),
            enum_name,
            value: s.clone(),
        }),
        KdlValue::Integer(_) => Ok(from_raw(val_to_int::<u8>(node, key, val, "u8")?)),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: enum_name,
            found: other.to_string(),
        }),
    }
}

/// Parse a closed enum that only accepts string tokens.
fn parse_token_only<T>(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
    enum_name: &'static str,
    from_str: fn(&str) -> Option<T>,
) -> Result<T, Error> {
    match val {
        KdlValue::String(s) => from_str(s).ok_or_else(|| Error::UnknownEnum {
            node: node.name().value().to_string(),
            key: key.to_string(),
            enum_name,
            value: s.clone(),
        }),
        other => Err(Error::InvalidValue {
            node: node.name().value().to_string(),
            key: key.to_string(),
            expected: enum_name,
            found: other.to_string(),
        }),
    }
}

/// Infer an [`AreaSectionKind`] from a standard Crystal or canonical kebab-case area name.
///
/// Used both by the exporter (to decide whether `kind=` can be omitted cleanly) and by the parser
/// (when an `area` node omits an explicit `kind=` property).
pub(crate) fn infer_area_kind_from_name(name: &str) -> Option<AreaSectionKind> {
    let lower = name.trim().to_ascii_lowercase();
    if let Some(k) = area_section_kind_token(&lower) {
        return Some(k);
    }
    if lower == "report header" || lower.starts_with("reportheader") {
        Some(AreaSectionKind::ReportHeader)
    } else if lower == "page header" || lower.starts_with("pageheader") {
        Some(AreaSectionKind::PageHeader)
    } else if lower.starts_with("group header") || lower.starts_with("groupheader") {
        Some(AreaSectionKind::GroupHeader)
    } else if lower == "details" || lower == "detail" || lower.starts_with("detailarea") {
        Some(AreaSectionKind::Detail)
    } else if lower.starts_with("group footer") || lower.starts_with("groupfooter") {
        Some(AreaSectionKind::GroupFooter)
    } else if lower == "report footer" || lower.starts_with("reportfooter") {
        Some(AreaSectionKind::ReportFooter)
    } else if lower == "page footer" || lower.starts_with("pagefooter") {
        Some(AreaSectionKind::PageFooter)
    } else {
        None
    }
}

fn area_section_kind_token(s: &str) -> Option<AreaSectionKind> {
    Some(match s {
        "report-header" => AreaSectionKind::ReportHeader,
        "page-header" => AreaSectionKind::PageHeader,
        "group-header" => AreaSectionKind::GroupHeader,
        "detail" => AreaSectionKind::Detail,
        "group-footer" => AreaSectionKind::GroupFooter,
        "report-footer" => AreaSectionKind::ReportFooter,
        "page-footer" => AreaSectionKind::PageFooter,
        _ => return None,
    })
}

pub(crate) fn alignment(node: &KdlNode, key: &str, val: &KdlValue) -> Result<Alignment, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "Alignment",
        |s| {
            Some(match s {
                "default" => Alignment::DefaultAlign,
                "left" => Alignment::LeftAlign,
                "center" => Alignment::HorizontalCenterAlign,
                "right" => Alignment::RightAlign,
                "justified" => Alignment::Justified,
                "decimal" => Alignment::Decimal,
                "top" => Alignment::TopAlign,
                "vcenter" => Alignment::VerticalCenterAlign,
                "bottom" => Alignment::BottomAlign,
                _ => return None,
            })
        },
        Alignment::Other,
    )
}

pub(crate) fn area_section_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<AreaSectionKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "AreaSectionKind",
        area_section_kind_token,
        AreaSectionKind::Other,
    )
}

pub(crate) fn line_style(node: &KdlNode, key: &str, val: &KdlValue) -> Result<LineStyle, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "LineStyle",
        |s| {
            Some(match s {
                "none" => LineStyle::NoLine,
                "single" => LineStyle::SingleLine,
                "double" => LineStyle::DoubleLine,
                "dash" => LineStyle::DashLine,
                "dot" => LineStyle::DotLine,
                "invalid" => LineStyle::FirstInvalidLineStyle,
                "blank" => LineStyle::BlankLine,
                _ => return None,
            })
        },
        LineStyle::Other,
    )
}

pub(crate) fn field_value_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<FieldValueType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "FieldValueType",
        |s| {
            Some(match s {
                "unknown" => FieldValueType::Unknown,
                "int8" => FieldValueType::Int8s,
                "int16" => FieldValueType::Int16s,
                "int32" => FieldValueType::Int32s,
                "uint32" => FieldValueType::Int32u,
                "number" => FieldValueType::Number,
                "currency" => FieldValueType::Currency,
                "boolean" => FieldValueType::Boolean,
                "string" => FieldValueType::String,
                "date" => FieldValueType::Date,
                "time" => FieldValueType::Time,
                "date-time" => FieldValueType::DateTime,
                "blob" => FieldValueType::Blob,
                "memo" => FieldValueType::PersistentMemo,
                _ => return None,
            })
        },
        FieldValueType::Other,
    )
}

pub(crate) fn field_ref_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<FieldRefKind, Error> {
    parse_token_only(node, key, val, "FieldRefKind", |s| {
        Some(match s {
            "database" => FieldRefKind::DatabaseField,
            "formula" => FieldRefKind::Formula,
            "summary" => FieldRefKind::Summary,
            "special" => FieldRefKind::Special,
            "group-name" => FieldRefKind::GroupName,
            "running-total" => FieldRefKind::RunningTotal,
            "parameter" => FieldRefKind::Parameter,
            "sql-expression" => FieldRefKind::SqlExpression,
            "unknown" => FieldRefKind::Unknown,
            _ => return None,
        })
    })
}

pub(crate) fn highlight_operator(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<HighlightOperator, Error> {
    parse_token_only(node, key, val, "HighlightOperator", |s| {
        Some(match s {
            "equal" => HighlightOperator::Equal,
            "not-equal" => HighlightOperator::NotEqual,
            "less-than" => HighlightOperator::LessThan,
            "less-or-equal" => HighlightOperator::LessOrEqual,
            "greater-than" => HighlightOperator::GreaterThan,
            "greater-or-equal" => HighlightOperator::GreaterOrEqual,
            "between" => HighlightOperator::Between,
            "not-between" => HighlightOperator::NotBetween,
            _ => return None,
        })
    })
}

pub(crate) fn sort_direction(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<SortDirection, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "SortDirection",
        |s| {
            Some(match s {
                "ascending" => SortDirection::AscendingOrder,
                "descending" => SortDirection::DescendingOrder,
                "none" => SortDirection::NoSortOrder,
                "top-n" => SortDirection::TopNOrder,
                "bottom-n" => SortDirection::BottomNOrder,
                _ => return None,
            })
        },
        SortDirection::Other,
    )
}

pub(crate) fn summary_operation(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<SummaryOperation, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "SummaryOperation",
        |s| {
            Some(match s {
                "sum" => SummaryOperation::Sum,
                "average" => SummaryOperation::Average,
                "sample-variance" => SummaryOperation::SampleVariance,
                "sample-std-dev" => SummaryOperation::SampleStandardDeviation,
                "maximum" => SummaryOperation::Maximum,
                "minimum" => SummaryOperation::Minimum,
                "count" => SummaryOperation::Count,
                "pop-variance" => SummaryOperation::PopVariance,
                "pop-std-dev" => SummaryOperation::PopStandardDeviation,
                "distinct-count" => SummaryOperation::DistinctCount,
                "correlation" => SummaryOperation::Correlation,
                "covariance" => SummaryOperation::Covariance,
                "weighted-average" => SummaryOperation::WeightedAvg,
                "median" => SummaryOperation::Median,
                "percentile" => SummaryOperation::Percentile,
                "nth-largest" => SummaryOperation::NthLargest,
                "nth-smallest" => SummaryOperation::NthSmallest,
                "mode" => SummaryOperation::Mode,
                "nth-most-frequent" => SummaryOperation::NthMostFrequent,
                _ => return None,
            })
        },
        SummaryOperation::Other,
    )
}

pub(crate) fn evaluation_condition(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<EvaluationConditionType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "EvaluationConditionType",
        |s| {
            Some(match s {
                "none" => EvaluationConditionType::NoCondition,
                "on-formula" => EvaluationConditionType::OnFormula,
                "on-change-of-field" => EvaluationConditionType::OnChangeOfField,
                "on-change-of-group" => EvaluationConditionType::OnChangeOfGroup,
                _ => return None,
            })
        },
        EvaluationConditionType::Other,
    )
}

pub(crate) fn reset_condition(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ResetConditionType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ResetConditionType",
        |s| {
            Some(match s {
                "none" => ResetConditionType::NoCondition,
                "on-change-of-field" => ResetConditionType::OnChangeOfField,
                "on-change-of-group" => ResetConditionType::OnChangeOfGroup,
                "on-formula" => ResetConditionType::OnFormula,
                _ => return None,
            })
        },
        ResetConditionType::Other,
    )
}

pub(crate) fn table_join_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<TableJoinKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "TableJoinKind",
        |s| {
            Some(match s {
                "inner" => TableJoinKind::Inner,
                "left-outer" => TableJoinKind::LeftOuter,
                "right-outer" => TableJoinKind::RightOuter,
                "full-outer" => TableJoinKind::FullOuter,
                _ => return None,
            })
        },
        TableJoinKind::Other,
    )
}

pub(crate) fn table_link_operator(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<TableLinkOperator, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "TableLinkOperator",
        |s| {
            Some(match s {
                "equal" => TableLinkOperator::Equal,
                "not-equal" => TableLinkOperator::NotEqual,
                "less-than" => TableLinkOperator::LessThan,
                "less-or-equal" => TableLinkOperator::LessOrEqual,
                "greater-than" => TableLinkOperator::GreaterThan,
                "greater-or-equal" => TableLinkOperator::GreaterOrEqual,
                _ => return None,
            })
        },
        TableLinkOperator::Other,
    )
}

pub(crate) fn connection_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ConnectionInfoKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ConnectionInfoKind",
        |s| {
            Some(match s {
                "unknown" => ConnectionInfoKind::Unknown,
                "crqe" => ConnectionInfoKind::CRQE,
                "sql" => ConnectionInfoKind::SQL,
                "file" => ConnectionInfoKind::File,
                "stored-procedure" => ConnectionInfoKind::StoreProcedure,
                _ => return None,
            })
        },
        ConnectionInfoKind::Other,
    )
}

pub(crate) fn parameter_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ParameterType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ParameterType",
        |s| {
            Some(match s {
                "report" => ParameterType::ReportParameter,
                "stored-procedure" => ParameterType::StoreProcedureParameter,
                _ => return None,
            })
        },
        ParameterType::Other,
    )
}

pub(crate) fn parameter_value_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ParameterValueKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ParameterValueKind",
        |s| {
            Some(match s {
                "string" => ParameterValueKind::StringParameter,
                "number" => ParameterValueKind::NumberParameter,
                "currency" => ParameterValueKind::CurrencyParameter,
                "boolean" => ParameterValueKind::BooleanParameter,
                "date" => ParameterValueKind::DateParameter,
                "time" => ParameterValueKind::TimeParameter,
                "date-time" => ParameterValueKind::DateTimeParameter,
                _ => return None,
            })
        },
        ParameterValueKind::Other,
    )
}

pub(crate) fn special_field_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<SpecialFieldType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "SpecialFieldType",
        |s| {
            Some(match s {
                "record-number" => SpecialFieldType::RecordNumber,
                "page-number" => SpecialFieldType::PageNumber,
                "page-n-of-m" => SpecialFieldType::PageNofM,
                "group-number" => SpecialFieldType::GroupNumber,
                "total-page-count" => SpecialFieldType::TotalPageCount,
                "print-date" => SpecialFieldType::PrintDate,
                "print-time" => SpecialFieldType::PrintTime,
                "modification-date" => SpecialFieldType::ModificationDate,
                "modification-time" => SpecialFieldType::ModificationTime,
                "data-date" => SpecialFieldType::DataDate,
                "data-time" => SpecialFieldType::DataTime,
                "record-selection" => SpecialFieldType::RecordSelection,
                "group-selection" => SpecialFieldType::GroupSelection,
                "report-title" => SpecialFieldType::ReportTitle,
                "report-comments" => SpecialFieldType::ReportComments,
                "file-author" => SpecialFieldType::FileAuthor,
                "file-path" => SpecialFieldType::FilePath,
                "file-creation-date" => SpecialFieldType::FileCreationDate,
                _ => return None,
            })
        },
        SpecialFieldType::Other,
    )
}

pub(crate) fn report_kind(node: &KdlNode, key: &str, val: &KdlValue) -> Result<ReportKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ReportKind",
        |s| {
            Some(match s {
                "columnar" => ReportKind::ColumnarReport,
                "label" => ReportKind::LabelReport,
                "multi-column" => ReportKind::MultiColumnReport,
                _ => return None,
            })
        },
        ReportKind::Other,
    )
}

pub(crate) fn report_style(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ReportStyle, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ReportStyle",
        |s| {
            Some(match s {
                "standard" => ReportStyle::Standard,
                "leading-break" => ReportStyle::LeadingBreak,
                "trailing-break" => ReportStyle::TrailingBreak,
                "table" => ReportStyle::Table,
                "drop-table" => ReportStyle::DropTable,
                "executive-leading-break" => ReportStyle::ExecutiveLeadingBreak,
                "executive-trailing-break" => ReportStyle::ExecutiveTrailingBreak,
                "shade" => ReportStyle::Shade,
                "red-blue-border" => ReportStyle::RedBlueBorder,
                "maroon-teal-box" => ReportStyle::MaroonTealBox,
                _ => return None,
            })
        },
        ReportStyle::Other,
    )
}

pub(crate) fn paper_orientation(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<PaperOrientation, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "PaperOrientation",
        |s| {
            Some(match s {
                "default" => PaperOrientation::DefaultPaperOrientation,
                "portrait" => PaperOrientation::Portrait,
                "landscape" => PaperOrientation::Landscape,
                _ => return None,
            })
        },
        PaperOrientation::Other,
    )
}

pub(crate) fn printer_duplex(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<PrinterDuplex, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "PrinterDuplex",
        |s| {
            Some(match s {
                "default" => PrinterDuplex::Default,
                "simplex" => PrinterDuplex::Simplex,
                "vertical" => PrinterDuplex::Vertical,
                "horizontal" => PrinterDuplex::Horizontal,
                _ => return None,
            })
        },
        PrinterDuplex::Other,
    )
}

pub(crate) fn paper_size(node: &KdlNode, key: &str, val: &KdlValue) -> Result<PaperSize, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "PaperSize",
        |s| {
            Some(match s {
                "default" => PaperSize::DefaultPaperSize,
                "letter" => PaperSize::PaperLetter,
                "tabloid" => PaperSize::PaperTabloid,
                "ledger" => PaperSize::PaperLedger,
                "legal" => PaperSize::PaperLegal,
                "statement" => PaperSize::PaperStatement,
                "executive" => PaperSize::PaperExecutive,
                "a3" => PaperSize::PaperA3,
                "a4" => PaperSize::PaperA4,
                "a5" => PaperSize::PaperA5,
                "b4" => PaperSize::PaperB4,
                "b5" => PaperSize::PaperB5,
                "folio" => PaperSize::PaperFolio,
                "quarto" => PaperSize::PaperQuarto,
                "note" => PaperSize::PaperNote,
                "10x14" => PaperSize::Paper10x14,
                "11x17" => PaperSize::Paper11x17,
                _ => return None,
            })
        },
        PaperSize::Code,
    )
}

pub(crate) fn paper_source(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<PaperSource, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "PaperSource",
        |s| {
            Some(match s {
                "auto" => PaperSource::Auto,
                "upper" => PaperSource::Upper,
                "lower" => PaperSource::Lower,
                "middle" => PaperSource::Middle,
                "manual" => PaperSource::Manual,
                "envelope" => PaperSource::Envelope,
                "envelope-manual" => PaperSource::EnvManual,
                "tractor" => PaperSource::Tractor,
                "small-format" => PaperSource::SmallFmt,
                "large-format" => PaperSource::LargeFmt,
                "large-capacity" => PaperSource::LargeCapacity,
                "cassette" => PaperSource::Cassette,
                "form-source" => PaperSource::FormSource,
                _ => return None,
            })
        },
        PaperSource::Code,
    )
}

pub(crate) fn negative_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<NegativeFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "NegativeFormat",
        |s| {
            Some(match s {
                "none" => NegativeFormat::NotNegative,
                "leading-minus" => NegativeFormat::LeadingMinus,
                "trailing-minus" => NegativeFormat::TrailingMinus,
                "parentheses" => NegativeFormat::Bracketed,
                _ => return None,
            })
        },
        NegativeFormat::Other,
    )
}

pub(crate) fn currency_symbol(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<CurrencySymbolFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "CurrencySymbolFormat",
        |s| {
            Some(match s {
                "none" => CurrencySymbolFormat::NoSymbol,
                "fixed" => CurrencySymbolFormat::FixedSymbol,
                "floating" => CurrencySymbolFormat::FloatingSymbol,
                _ => return None,
            })
        },
        CurrencySymbolFormat::Other,
    )
}

pub(crate) fn vertical_alignment(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<VerticalAlignment, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "VerticalAlignment",
        |s| {
            Some(match s {
                "top" => VerticalAlignment::Top,
                "center" => VerticalAlignment::VerticalCenter,
                "bottom" => VerticalAlignment::Bottom,
                _ => return None,
            })
        },
        VerticalAlignment::Other,
    )
}

pub(crate) fn currency_position(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<CurrencyPosition, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "CurrencyPosition",
        |s| {
            Some(match s {
                "lead-in" => CurrencyPosition::LeadingCurrencyInsideNegative,
                "lead-out" => CurrencyPosition::LeadingCurrencyOutsideNegative,
                "trail-in" => CurrencyPosition::TrailingCurrencyInsideNegative,
                "trail-out" => CurrencyPosition::TrailingCurrencyOutsideNegative,
                _ => return None,
            })
        },
        CurrencyPosition::Other,
    )
}

pub(crate) fn rounding_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<RoundingFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "RoundingFormat",
        |s| {
            Some(match s {
                "hundredth" => RoundingFormat::RoundToHundredth,
                "unit" => RoundingFormat::RoundToUnit,
                "tenth" => RoundingFormat::RoundToTenth,
                "thousandth" => RoundingFormat::RoundToThousandth,
                "ten-thousandth" => RoundingFormat::RoundToTenThousandth,
                "hundred-thousandth" => RoundingFormat::RoundToHundredThousandth,
                "millionth" => RoundingFormat::RoundToMillionth,
                "ten" => RoundingFormat::RoundToTen,
                "hundred" => RoundingFormat::RoundToHundred,
                "thousand" => RoundingFormat::RoundToThousand,
                _ => return None,
            })
        },
        RoundingFormat::Other,
    )
}

pub(crate) fn boolean_output(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<BooleanOutputType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "BooleanOutputType",
        |s| {
            Some(match s {
                "true-false" => BooleanOutputType::TrueOrFalse,
                "t-f" => BooleanOutputType::TOrF,
                "yes-no" => BooleanOutputType::YesOrNo,
                "y-n" => BooleanOutputType::YOrN,
                "one-zero" => BooleanOutputType::OneOrZero,
                _ => return None,
            })
        },
        BooleanOutputType::Other,
    )
}

pub(crate) fn day_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<DayFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DayFormat",
        |s| {
            Some(match s {
                "numeric" => DayFormat::NumericDay,
                "leading-zero" => DayFormat::LeadingZeroNumericDay,
                "none" => DayFormat::NoDay,
                _ => return None,
            })
        },
        DayFormat::Other,
    )
}

pub(crate) fn month_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<MonthFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "MonthFormat",
        |s| {
            Some(match s {
                "numeric" => MonthFormat::NumericMonth,
                "leading-zero" => MonthFormat::LeadingZeroNumericMonth,
                "short" => MonthFormat::ShortMonth,
                "long" => MonthFormat::LongMonth,
                "none" => MonthFormat::NoMonth,
                _ => return None,
            })
        },
        MonthFormat::Other,
    )
}

pub(crate) fn year_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<YearFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "YearFormat",
        |s| {
            Some(match s {
                "short" => YearFormat::ShortYear,
                "long" => YearFormat::LongYear,
                "none" => YearFormat::NoYear,
                _ => return None,
            })
        },
        YearFormat::Other,
    )
}

pub(crate) fn date_system_default(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DateSystemDefaultType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DateSystemDefaultType",
        |s| {
            Some(match s {
                "windows-long" => DateSystemDefaultType::UseWindowsLongDate,
                "windows-short" => DateSystemDefaultType::UseWindowsShortDate,
                "none" => DateSystemDefaultType::NotUsingWindowsDefaults,
                _ => return None,
            })
        },
        DateSystemDefaultType::Other,
    )
}

pub(crate) fn reading_order(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ReadingOrder, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ReadingOrder",
        |s| {
            Some(match s {
                "ltr" => ReadingOrder::LeftToRight,
                "rtl" => ReadingOrder::RightToLeft,
                _ => return None,
            })
        },
        ReadingOrder::Other,
    )
}

pub(crate) fn date_order(node: &KdlNode, key: &str, val: &KdlValue) -> Result<DateOrder, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DateOrder",
        |s| {
            Some(match s {
                "ymd" => DateOrder::YearMonthDay,
                "dmy" => DateOrder::DayMonthYear,
                "mdy" => DateOrder::MonthDayYear,
                _ => return None,
            })
        },
        DateOrder::Other,
    )
}

pub(crate) fn time_base(node: &KdlNode, key: &str, val: &KdlValue) -> Result<TimeBase, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "TimeBase",
        |s| {
            Some(match s {
                "12-hour" => TimeBase::TwelveHour,
                "24-hour" => TimeBase::TwentyFourHour,
                _ => return None,
            })
        },
        TimeBase::Other,
    )
}

pub(crate) fn am_pm_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<AMPMFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "AMPMFormat",
        |s| {
            Some(match s {
                "before" => AMPMFormat::AMPMBefore,
                "after" => AMPMFormat::AMPMAfter,
                _ => return None,
            })
        },
        AMPMFormat::Other,
    )
}

pub(crate) fn hour_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<HourFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "HourFormat",
        |s| {
            Some(match s {
                "numeric" => HourFormat::NumericHour,
                "no-leading-zero" => HourFormat::NoLeadingZeroNumericHour,
                "none" => HourFormat::NoHour,
                _ => return None,
            })
        },
        HourFormat::Other,
    )
}

pub(crate) fn minute_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<MinuteFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "MinuteFormat",
        |s| {
            Some(match s {
                "numeric" => MinuteFormat::NumericMinute,
                "no-leading-zero" => MinuteFormat::NoLeadingZeroNumericMinute,
                "none" => MinuteFormat::NoMinute,
                _ => return None,
            })
        },
        MinuteFormat::Other,
    )
}

pub(crate) fn second_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<SecondFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "SecondFormat",
        |s| {
            Some(match s {
                "numeric" => SecondFormat::NumericSecond,
                "no-leading-zero" => SecondFormat::NoLeadingZeroNumericSecond,
                "none" => SecondFormat::NoSecond,
                _ => return None,
            })
        },
        SecondFormat::Other,
    )
}

pub(crate) fn date_time_order(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DateTimeOrder, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DateTimeOrder",
        |s| {
            Some(match s {
                "date-then-time" => DateTimeOrder::DateThenTime,
                "time-then-date" => DateTimeOrder::TimeThenDate,
                "date-only" => DateTimeOrder::DateOnly,
                "time-only" => DateTimeOrder::TimeOnly,
                _ => return None,
            })
        },
        DateTimeOrder::Other,
    )
}

pub(crate) fn text_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<TextFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "TextFormat",
        |s| {
            Some(match s {
                "standard" => TextFormat::StandardText,
                "rtf" => TextFormat::RTFText,
                "html" => TextFormat::HTMLText,
                _ => return None,
            })
        },
        TextFormat::Other,
    )
}

pub(crate) fn hyperlink_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<HyperlinkType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "HyperlinkType",
        |s| {
            Some(match s {
                "none" => HyperlinkType::NoHyperlink,
                "email" => HyperlinkType::AnEMailAddress,
                "url" => HyperlinkType::Website,
                "html" => HyperlinkType::Html,
                "current-website-field" => HyperlinkType::CurrentWebsiteField,
                "report-part-drilldown" => HyperlinkType::ReportPartDrilldown,
                "another-report-object" => HyperlinkType::AnotherReportObject,
                _ => return None,
            })
        },
        HyperlinkType::Other,
    )
}

pub(crate) fn picture_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<PictureType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "PictureType",
        |s| {
            Some(match s {
                "bitmap" => PictureType::Bitmap,
                "metafile" => PictureType::Metafile,
                "ole" => PictureType::Ole,
                "other" => PictureType::OtherKnown,
                _ => return None,
            })
        },
        PictureType::Other,
    )
}

pub(crate) fn formula_syntax(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<FormulaSyntax, Error> {
    parse_token_only(node, key, val, "FormulaSyntax", |s| {
        Some(match s {
            "crystal" => FormulaSyntax::Crystal,
            "basic" => FormulaSyntax::Basic,
            _ => return None,
        })
    })
}

pub(crate) fn chart_graph_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartGraphType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ChartGraphType",
        |s| {
            Some(match s {
                "bar" => ChartGraphType::Bar,
                "line" => ChartGraphType::Line,
                "area" => ChartGraphType::Area,
                "pie" => ChartGraphType::Pie,
                "doughnut" => ChartGraphType::Doughnut,
                "riser-3d" => ChartGraphType::Riser3D,
                "surface-3d" => ChartGraphType::Surface3D,
                "scatter" => ChartGraphType::Scatter,
                "radar" => ChartGraphType::Radar,
                "bubble" => ChartGraphType::Bubble,
                "stock" => ChartGraphType::Stock,
                "numeric-axis" => ChartGraphType::NumericAxis,
                "gauge" => ChartGraphType::Gauge,
                "gantt" => ChartGraphType::Gantt,
                "funnel" => ChartGraphType::Funnel,
                "histogram" => ChartGraphType::Histogram,
                _ => return None,
            })
        },
        ChartGraphType::Other,
    )
}

pub(crate) fn chart_layout_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartLayoutType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ChartLayoutType",
        |s| {
            Some(match s {
                "group" => ChartLayoutType::Group,
                "detail" => ChartLayoutType::Detail,
                "cross-tab" => ChartLayoutType::CrossTab,
                "olap" => ChartLayoutType::OLAP,
                _ => return None,
            })
        },
        ChartLayoutType::Other,
    )
}

pub(crate) fn chart_legend_position(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartLegendPosition, Error> {
    parse_token_only(node, key, val, "ChartLegendPosition", |s| {
        Some(match s {
            "right" => ChartLegendPosition::Right,
            "left" => ChartLegendPosition::Left,
            "bottom-center" => ChartLegendPosition::BottomCenter,
            "custom" => ChartLegendPosition::Custom,
            _ => return None,
        })
    })
}

pub(crate) fn chart_grid_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartGridType, Error> {
    parse_token_only(node, key, val, "ChartGridType", |s| {
        Some(match s {
            "none" => ChartGridType::None,
            "minor" => ChartGridType::Minor,
            "major" => ChartGridType::Major,
            "both" => ChartGridType::Both,
            _ => return None,
        })
    })
}

pub(crate) fn chart_category_period(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartCategoryPeriod, Error> {
    parse_token_only(node, key, val, "ChartCategoryPeriod", |s| {
        Some(match s {
            "daily" => ChartCategoryPeriod::Daily,
            "weekly" => ChartCategoryPeriod::Weekly,
            "biweekly" => ChartCategoryPeriod::Biweekly,
            "semimonthly" => ChartCategoryPeriod::Semimonthly,
            "monthly" => ChartCategoryPeriod::Monthly,
            "quarterly" => ChartCategoryPeriod::Quarterly,
            "semiannually" => ChartCategoryPeriod::SemiAnnually,
            "annually" => ChartCategoryPeriod::Annually,
            _ => return None,
        })
    })
}

pub(crate) fn chart_view_angle(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartViewAngle, Error> {
    parse_token_only(node, key, val, "ChartViewAngle", |s| {
        Some(match s {
            "standard" => ChartViewAngle::Standard,
            "tall" => ChartViewAngle::TallView,
            "top" => ChartViewAngle::TopView,
            "distorted" => ChartViewAngle::DistortedView,
            "short" => ChartViewAngle::ShortView,
            "group-eye" => ChartViewAngle::GroupEyeView,
            "group-emphasis" => ChartViewAngle::GroupEmphasisView,
            "few-series" => ChartViewAngle::FewSeriesView,
            "few-groups" => ChartViewAngle::FewGroupsView,
            "distorted-std" => ChartViewAngle::DistortedStdView,
            "thick-groups" => ChartViewAngle::ThickGroupsView,
            "shorter" => ChartViewAngle::ShorterView,
            "thick-series" => ChartViewAngle::ThickSeriesView,
            "thick-std" => ChartViewAngle::ThickStdView,
            "birds-eye" => ChartViewAngle::BirdsEyeView,
            "max" => ChartViewAngle::MaxView,
            _ => return None,
        })
    })
}

pub(crate) fn day_of_week_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DayOfWeekFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DayOfWeekFormat",
        |s| {
            Some(match s {
                "short" => DayOfWeekFormat::ShortDayOfWeek,
                "long" => DayOfWeekFormat::LongDayOfWeek,
                "none" => DayOfWeekFormat::NoDayOfWeek,
                _ => return None,
            })
        },
        DayOfWeekFormat::Other,
    )
}

pub(crate) fn era_format(node: &KdlNode, key: &str, val: &KdlValue) -> Result<EraFormat, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "EraFormat",
        |s| {
            Some(match s {
                "short" => EraFormat::ShortEra,
                "long" => EraFormat::LongEra,
                "none" => EraFormat::NoEra,
                _ => return None,
            })
        },
        EraFormat::Other,
    )
}

pub(crate) fn calendar_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<CalendarType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "CalendarType",
        |s| {
            Some(match s {
                "gregorian" => CalendarType::GregorianCalendar,
                "gregorian-us" => CalendarType::GregorianUSCalendar,
                "japanese" => CalendarType::JapaneseCalendar,
                "taiwanese" => CalendarType::TaiwaneseCalendar,
                "korean" => CalendarType::KoreanCalendar,
                "hijri" => CalendarType::HijriCalendar,
                "thai" => CalendarType::ThaiCalendar,
                "hebrew" => CalendarType::HebrewCalendar,
                "gregorian-me-french" => CalendarType::GregorianMEFrenchCalendar,
                "gregorian-arabic" => CalendarType::GregorianArabicCalendar,
                "gregorian-xlit-english" => CalendarType::GregorianXlitEnglishCalendar,
                "gregorian-xlit-french" => CalendarType::GregorianXlitFrenchCalendar,
                _ => return None,
            })
        },
        CalendarType::Other,
    )
}

pub(crate) fn day_of_week_position(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DayOfWeekPosition, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DayOfWeekPosition",
        |s| {
            Some(match s {
                "leading" => DayOfWeekPosition::LeadingPosition,
                "trailing" => DayOfWeekPosition::TrailingPosition,
                _ => return None,
            })
        },
        DayOfWeekPosition::Other,
    )
}

pub(crate) fn day_of_week_enclosure(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DayOfWeekEnclosure, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DayOfWeekEnclosure",
        |s| {
            Some(match s {
                "none" => DayOfWeekEnclosure::NotEnclosed,
                "parentheses" => DayOfWeekEnclosure::InParentheses,
                "fw-parentheses" => DayOfWeekEnclosure::InFWParentheses,
                "square-brackets" => DayOfWeekEnclosure::InSquareBrackets,
                "fw-square-brackets" => DayOfWeekEnclosure::InFWSquareBrackets,
                _ => return None,
            })
        },
        DayOfWeekEnclosure::Other,
    )
}

pub(crate) fn formula_variable_scope(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<FormulaVariableScope, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "FormulaVariableScope",
        |s| {
            Some(match s {
                "shared" => FormulaVariableScope::Shared,
                "global" => FormulaVariableScope::Global,
                "local" => FormulaVariableScope::Local,
                _ => return None,
            })
        },
        FormulaVariableScope::Other,
    )
}

pub(crate) fn parameter_display_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ParameterDisplayType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ParameterDisplayType",
        |s| {
            Some(match s {
                "description-and-value" => ParameterDisplayType::DescriptionAndValue,
                "description" => ParameterDisplayType::Description,
                "value" => ParameterDisplayType::Value,
                _ => return None,
            })
        },
        ParameterDisplayType::Other,
    )
}

pub(crate) fn parameter_sort_order(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ParameterSortOrder, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "ParameterSortOrder",
        |s| {
            Some(match s {
                "none" => ParameterSortOrder::NoSort,
                "alphabetical-ascending" => ParameterSortOrder::AlphabeticalAscending,
                "alphabetical-descending" => ParameterSortOrder::AlphabeticalDescending,
                _ => return None,
            })
        },
        ParameterSortOrder::Other,
    )
}

pub(crate) fn discrete_or_range_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<DiscreteOrRangeKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "DiscreteOrRangeKind",
        |s| {
            Some(match s {
                "discrete" => DiscreteOrRangeKind::DiscreteValue,
                "range" => DiscreteOrRangeKind::RangeValue,
                "discrete-and-range" => DiscreteOrRangeKind::DiscreteAndRangeValue,
                _ => return None,
            })
        },
        DiscreteOrRangeKind::Other,
    )
}

pub(crate) fn range_bound_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<RangeBoundType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "RangeBoundType",
        |s| {
            Some(match s {
                "open" => RangeBoundType::NoBound,
                "inclusive" => RangeBoundType::BoundInclusive,
                "exclusive" => RangeBoundType::BoundExclusive,
                _ => return None,
            })
        },
        RangeBoundType::Other,
    )
}

pub(crate) fn lov_source_kind(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<LovSourceKind, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "LovSourceKind",
        |s| {
            Some(match s {
                "table" => LovSourceKind::Table,
                "view" => LovSourceKind::View,
                "stored-procedure" => LovSourceKind::StoredProcedure,
                "command" => LovSourceKind::Command,
                _ => return None,
            })
        },
        LovSourceKind::Other,
    )
}

pub(crate) fn formula_null_treatment(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<FormulaNullTreatment, Error> {
    parse_token_only(node, key, val, "FormulaNullTreatment", |s| {
        Some(match s {
            "exception" => FormulaNullTreatment::Exception,
            "default-value" => FormulaNullTreatment::DefaultValue,
            _ => return None,
        })
    })
}

pub(crate) fn line_spacing_type(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<LineSpacingType, Error> {
    parse_with_raw(
        node,
        key,
        val,
        "LineSpacingType",
        |s| {
            Some(match s {
                "multiple" => LineSpacingType::Multiple,
                "exact" => LineSpacingType::Exact,
                _ => return None,
            })
        },
        LineSpacingType::Other,
    )
}

pub(crate) fn chart_bar_size(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartBarSize, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartBarSize",
        |s| {
            Some(match s {
                "min" => ChartBarSize::Min,
                "small" => ChartBarSize::Small,
                "average" => ChartBarSize::Average,
                "large" => ChartBarSize::Large,
                "max" => ChartBarSize::Max,
                _ => return None,
            })
        },
        ChartBarSize::Other,
    )
}

pub(crate) fn chart_pie_size(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartPieSize, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartPieSize",
        |s| {
            Some(match s {
                "max" => ChartPieSize::Max,
                "large" => ChartPieSize::Large,
                "average" => ChartPieSize::Average,
                "small" => ChartPieSize::Small,
                "min" => ChartPieSize::Min,
                _ => return None,
            })
        },
        ChartPieSize::Other,
    )
}

pub(crate) fn chart_slice_detachment(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartSliceDetachment, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartSliceDetachment",
        |s| {
            Some(match s {
                "none" => ChartSliceDetachment::NoDetachment,
                "smallest" => ChartSliceDetachment::SmallestSlice,
                "largest" => ChartSliceDetachment::LargestSlice,
                _ => return None,
            })
        },
        ChartSliceDetachment::Other,
    )
}

pub(crate) fn chart_marker_size(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartMarkerSize, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartMarkerSize",
        |s| {
            Some(match s {
                "small" => ChartMarkerSize::Small,
                "medium-small" => ChartMarkerSize::MediumSmall,
                "medium" => ChartMarkerSize::Medium,
                "medium-large" => ChartMarkerSize::MediumLarge,
                "large" => ChartMarkerSize::Large,
                _ => return None,
            })
        },
        ChartMarkerSize::Other,
    )
}

pub(crate) fn chart_marker_shape(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartMarkerShape, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartMarkerShape",
        |s| {
            Some(match s {
                "rectangle" => ChartMarkerShape::Rectangle,
                "circle" => ChartMarkerShape::Circle,
                "diamond" => ChartMarkerShape::Diamond,
                "triangle" => ChartMarkerShape::Triangle,
                _ => return None,
            })
        },
        ChartMarkerShape::Other,
    )
}

pub(crate) fn chart_color_mode(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartColorMode, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartColorMode",
        |s| {
            Some(match s {
                "color" => ChartColorMode::Color,
                "black-and-white" => ChartColorMode::BlackAndWhite,
                _ => return None,
            })
        },
        ChartColorMode::Other,
    )
}

pub(crate) fn chart_data_point(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartDataPoint, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartDataPoint",
        |s| {
            Some(match s {
                "none" => ChartDataPoint::None,
                "show-label" => ChartDataPoint::ShowLabel,
                "show-value" => ChartDataPoint::ShowValue,
                _ => return None,
            })
        },
        ChartDataPoint::Other,
    )
}

pub(crate) fn chart_legend_layout(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartLegendLayout, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartLegendLayout",
        |s| {
            Some(match s {
                "percentage" => ChartLegendLayout::Percentage,
                "amount" => ChartLegendLayout::Amount,
                "custom" => ChartLegendLayout::Custom,
                _ => return None,
            })
        },
        ChartLegendLayout::Other,
    )
}

pub(crate) fn chart_number_format(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartNumberFormat, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartNumberFormat",
        |s| {
            Some(match s {
                "no-decimal" => ChartNumberFormat::NoDecimal,
                "one-decimal" => ChartNumberFormat::OneDecimal,
                "two-decimal" => ChartNumberFormat::TwoDecimal,
                "currency-no-decimal" => ChartNumberFormat::CurrencyNoDecimal,
                "currency-two-decimal" => ChartNumberFormat::CurrencyTwoDecimal,
                "percent-no-decimal" => ChartNumberFormat::PercentNoDecimal,
                "percent-one-decimal" => ChartNumberFormat::PercentOneDecimal,
                "percent-two-decimal" => ChartNumberFormat::PercentTwoDecimal,
                _ => return None,
            })
        },
        ChartNumberFormat::Other,
    )
}

pub(crate) fn chart_division_method(
    node: &KdlNode,
    key: &str,
    val: &KdlValue,
) -> Result<ChartDivisionMethod, Error> {
    parse_with_raw_u8(
        node,
        key,
        val,
        "ChartDivisionMethod",
        |s| {
            Some(match s {
                "automatic" => ChartDivisionMethod::Automatic,
                "manual" => ChartDivisionMethod::Manual,
                _ => return None,
            })
        },
        ChartDivisionMethod::Other,
    )
}

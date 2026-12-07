//! KDL → formatting sub-tree parsers (the inverse of [`crate::format`]).

use kdl::KdlNode;
use rpt_model::{
    BooleanFieldFormat, Border, Color, DateFieldFormat, DateTimeFieldFormat, Font, FontColor,
    IndentAndSpacingFormat, LineSpacing, NumericFieldFormat, StringFieldFormat, TimeFieldFormat,
    Twips,
};

use crate::error::Error;
use crate::parse_enums as enums;
use crate::parse_util::{
    children, flag, opt_color_prop, opt_f32_prop, opt_int_prop, opt_str_arg, prop, req_str_arg,
    str_prop_or_empty,
};

/// Parse a `when "<name>" "<body>"` condition-formula node.
pub(crate) fn parse_when_node(node: &KdlNode) -> Result<(String, String), Error> {
    let name = req_str_arg(node, 0, "condition formula name")?.to_string();
    let body = req_str_arg(node, 1, "condition formula body")?.to_string();
    Ok((name, body))
}

/// Parse a `font` child node into a [`FontColor`].
pub(crate) fn parse_font_node(node: &KdlNode) -> Result<FontColor, Error> {
    let name = opt_str_arg(node, 0)?.unwrap_or("").to_string();
    let size_pt = opt_f32_prop(node, "size")?.unwrap_or(0.0);
    let bold = flag(node, "bold")?;
    let italic = flag(node, "italic")?;
    let underline = flag(node, "underline")?;
    let strikethrough = flag(node, "strikethrough")?;
    let weight = opt_int_prop::<i32>(node, "weight", "i32")?.unwrap_or(0);
    let charset = opt_int_prop::<i16>(node, "charset", "i16")?.unwrap_or(0);
    let color = opt_color_prop(node, "color")?.unwrap_or_else(Color::default);

    let mut condition_formulas = Vec::new();
    for child in children(node) {
        match child.name().value() {
            "when" => condition_formulas.push(parse_when_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "font".to_string(),
                });
            }
        }
    }

    Ok(FontColor {
        color,
        font: Font {
            name,
            size_pt,
            bold,
            italic,
            underline,
            strikethrough,
            weight,
            charset,
        },
        condition_formulas,
    })
}

/// Parse a `border` child node into a [`Border`].
pub(crate) fn parse_border_node(node: &KdlNode) -> Result<Border, Error> {
    let mut b = Border::default();
    if let Some(v) = prop(node, "top") {
        b.top = enums::line_style(node, "top", v)?;
    }
    if let Some(v) = prop(node, "bottom") {
        b.bottom = enums::line_style(node, "bottom", v)?;
    }
    if let Some(v) = prop(node, "left") {
        b.left = enums::line_style(node, "left", v)?;
    }
    if let Some(v) = prop(node, "right") {
        b.right = enums::line_style(node, "right", v)?;
    }
    b.has_drop_shadow = flag(node, "drop-shadow")?;
    b.tight_horizontal = flag(node, "tight-horizontal")?;
    b.border_color = opt_color_prop(node, "color")?;
    b.background_color = opt_color_prop(node, "background")?;

    for child in children(node) {
        match child.name().value() {
            "when" => b.condition_formulas.push(parse_when_node(child)?),
            other => {
                return Err(Error::UnexpectedNode {
                    found: other.to_string(),
                    context: "border".to_string(),
                });
            }
        }
    }
    Ok(b)
}

/// Parse a `numeric` or `currency-numeric` child node into a [`NumericFieldFormat`].
pub(crate) fn parse_numeric_node(node: &KdlNode) -> Result<NumericFieldFormat, Error> {
    let mut nf = NumericFieldFormat::default();
    if let Some(dec) = opt_int_prop::<i32>(node, "decimals", "i32")? {
        nf.decimal_places = dec;
    }
    if let Some(v) = prop(node, "rounding") {
        nf.rounding = enums::rounding_format(node, "rounding", v)?;
    }
    if let Some(v) = prop(node, "negative") {
        nf.negative = enums::negative_format(node, "negative", v)?;
    }
    if let Some(v) = prop(node, "currency-symbol") {
        nf.currency_symbol = enums::currency_symbol(node, "currency-symbol", v)?;
    }
    if let Some(v) = prop(node, "currency-position") {
        nf.currency_position = enums::currency_position(node, "currency-position", v)?;
    }
    if flag(node, "no-thousands-separator")? {
        nf.thousands_separator = false;
    }
    if flag(node, "suppress-if-zero")? {
        nf.suppress_if_zero = true;
    }
    if flag(node, "no-lead-zero")? {
        nf.use_lead_zero = false;
    }
    if flag(node, "reverse-sign")? {
        nf.display_reverse_sign = true;
    }
    if flag(node, "one-currency-symbol-per-page")? {
        nf.one_currency_symbol_per_page = true;
    }
    nf.zero_value_string = str_prop_or_empty(node, "zero-value")?;
    nf.decimal_symbol = str_prop_or_empty(node, "decimal-symbol")?;
    nf.thousand_symbol = str_prop_or_empty(node, "thousand-symbol")?;
    nf.currency_symbol_text = str_prop_or_empty(node, "currency-text")?;
    Ok(nf)
}

/// Parse a `date` child node into a [`DateFieldFormat`].
pub(crate) fn parse_date_node(node: &KdlNode) -> Result<DateFieldFormat, Error> {
    let mut df = DateFieldFormat::default();
    if let Some(v) = prop(node, "order") {
        df.date_order = enums::date_order(node, "order", v)?;
    }
    if let Some(v) = prop(node, "day") {
        df.day = enums::day_format(node, "day", v)?;
    }
    if let Some(v) = prop(node, "month") {
        df.month = enums::month_format(node, "month", v)?;
    }
    if let Some(v) = prop(node, "year") {
        df.year = enums::year_format(node, "year", v)?;
    }
    if let Some(v) = prop(node, "system-default") {
        df.system_default = enums::date_system_default(node, "system-default", v)?;
    }
    if let Some(v) = prop(node, "day-of-week") {
        df.day_of_week = enums::day_of_week_format(node, "day-of-week", v)?;
    }
    if let Some(v) = prop(node, "era") {
        df.era = enums::era_format(node, "era", v)?;
    }
    if let Some(v) = prop(node, "calendar") {
        df.calendar = enums::calendar_type(node, "calendar", v)?;
    }
    if let Some(v) = prop(node, "day-of-week-position") {
        df.day_of_week_position = enums::day_of_week_position(node, "day-of-week-position", v)?;
    }
    if let Some(v) = prop(node, "day-of-week-enclosure") {
        df.day_of_week_enclosure = enums::day_of_week_enclosure(node, "day-of-week-enclosure", v)?;
    }
    df.prefix_separator = str_prop_or_empty(node, "prefix-separator")?;
    df.first_separator = str_prop_or_empty(node, "first-separator")?;
    df.second_separator = str_prop_or_empty(node, "second-separator")?;
    df.suffix_separator = str_prop_or_empty(node, "suffix-separator")?;
    df.day_of_week_separator = str_prop_or_empty(node, "day-of-week-separator")?;
    Ok(df)
}

/// Parse a `time` child node into a [`TimeFieldFormat`].
pub(crate) fn parse_time_node(node: &KdlNode) -> Result<TimeFieldFormat, Error> {
    let mut tf = TimeFieldFormat::default();
    if let Some(v) = prop(node, "base") {
        tf.time_base = enums::time_base(node, "base", v)?;
    }
    if let Some(v) = prop(node, "am-pm") {
        tf.am_pm_format = enums::am_pm_format(node, "am-pm", v)?;
    }
    if let Some(v) = prop(node, "hour") {
        tf.hour = enums::hour_format(node, "hour", v)?;
    }
    if let Some(v) = prop(node, "minute") {
        tf.minute = enums::minute_format(node, "minute", v)?;
    }
    if let Some(v) = prop(node, "second") {
        tf.second = enums::second_format(node, "second", v)?;
    }
    tf.am_string = str_prop_or_empty(node, "am")?;
    tf.pm_string = str_prop_or_empty(node, "pm")?;
    tf.hour_minute_separator = str_prop_or_empty(node, "hour-minute-separator")?;
    tf.minute_second_separator = str_prop_or_empty(node, "minute-second-separator")?;
    Ok(tf)
}

/// Parse a `date-time` child node into a [`DateTimeFieldFormat`].
pub(crate) fn parse_date_time_node(node: &KdlNode) -> Result<DateTimeFieldFormat, Error> {
    let mut dtf = DateTimeFieldFormat::default();
    if let Some(v) = prop(node, "order") {
        dtf.order = enums::date_time_order(node, "order", v)?;
    }
    dtf.separator = str_prop_or_empty(node, "separator")?;
    Ok(dtf)
}

/// Parse optional indentation and line-spacing properties into an [`IndentAndSpacingFormat`].
pub(crate) fn parse_indent_props(node: &KdlNode) -> Result<IndentAndSpacingFormat, Error> {
    let mut line_spacing = LineSpacing::default();
    if let Some(v) = prop(node, "line-spacing-type") {
        line_spacing.spacing_type = enums::line_spacing_type(node, "line-spacing-type", v)?;
    }
    if let Some(raw) = opt_int_prop::<u32>(node, "line-spacing", "u32")? {
        line_spacing.raw = raw;
    }
    Ok(IndentAndSpacingFormat {
        first_line_indent: Twips(
            opt_int_prop::<i32>(node, "first-line-indent", "i32")?.unwrap_or(0),
        ),
        left_indent: Twips(opt_int_prop::<i32>(node, "left-indent", "i32")?.unwrap_or(0)),
        right_indent: Twips(opt_int_prop::<i32>(node, "right-indent", "i32")?.unwrap_or(0)),
        line_spacing,
    })
}

/// Parse a `string` child node into a [`StringFieldFormat`].
pub(crate) fn parse_string_node(node: &KdlNode) -> Result<StringFieldFormat, Error> {
    let mut sf = StringFieldFormat::default();
    if let Some(v) = prop(node, "text-format") {
        sf.text_format = enums::text_format(node, "text-format", v)?;
    }
    if flag(node, "word-wrap")? {
        sf.enable_word_wrap = true;
    }
    if let Some(m) = opt_int_prop::<u16>(node, "max-lines", "u16")? {
        sf.max_number_of_lines = m;
    }
    if let Some(v) = prop(node, "reading-order") {
        sf.reading_order = enums::reading_order(node, "reading-order", v)?;
    }
    sf.indent = parse_indent_props(node)?;
    Ok(sf)
}

/// Parse a `boolean` child node into a [`BooleanFieldFormat`].
pub(crate) fn parse_boolean_node(node: &KdlNode) -> Result<BooleanFieldFormat, Error> {
    let mut bf = BooleanFieldFormat::default();
    if let Some(v) = prop(node, "output") {
        bf.output_type = enums::boolean_output(node, "output", v)?;
    }
    Ok(bf)
}

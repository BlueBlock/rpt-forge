//! Pure data-aggregation helpers for charts and cross-tabs, computed over the [`Dataset`] rather than
//! hosted on the formatter: the per-group / per-category series a chart plots, and the pivot grid a
//! cross-tab draws. Each takes the dataset (plus the render locale / formula registry) explicitly, so
//! the formatter calls them instead of owning the aggregation.

use crate::crosstab;
use rpt_data::{compare_values, value_key, Dataset, FormulaRegistry, GroupInstance, Row};
use rpt_format_value::Locale;
use rpt_formula::eval::Value;
use rpt_formula::token::{brace_groups, last_segment, strip_braces};
use rpt_model::SummaryOperation;

use crate::resolve::{eval_field_ref, eval_field_ref_reported};
use rpt_model::{self as m};

/// One chart series: its name and one aggregated value per category.
type ChartSeries = (String, Vec<f64>);
/// A chart's category-axis labels paired with its series — `(categories, series)`.
type CategorySeries = (Vec<String>, Vec<ChartSeries>);

/// Compute the cross-tab pivot for a single row × column dimension using default numeric
/// formatting (2 decimals for amounts, whole numbers for counts). See
/// [`crosstab_pivot_multilevel_rows`] for multi-level nested axes, group-scoped rows, and
/// per-measure format overrides.
#[cfg(test)]
pub(crate) fn crosstab_pivot(
    dataset: &Dataset,
    formulas: &FormulaRegistry,
    locale: &Locale,
    row_dim: &m::CrossTabDimension,
    col_dim: &m::CrossTabDimension,
    measures: &[m::CrossTabMeasure],
    diag: Option<(&crate::DiagSink, &str)>,
) -> crosstab::Grid {
    crosstab_pivot_multilevel(
        dataset,
        formulas,
        locale,
        &[row_dim],
        &[col_dim],
        measures,
        &[],
        diag,
    )
}

/// One node in a hierarchical cross-tab axis tree (used to sort siblings ascending at every level
/// and emit depth-first leaf + intermediate-subtotal [`crosstab::AxisSlot`]s).
struct AxisNode {
    key: String,
    value: Value,
    children: Vec<AxisNode>,
}

impl AxisNode {
    fn insert(&mut self, keys: &[String], values: &[Value]) {
        let Some((head_k, rest_k)) = keys.split_first() else {
            return;
        };
        let (head_v, rest_v) = values
            .split_first()
            .expect("axis keys and values have equal length");
        let child = match self.children.iter_mut().find(|c| &c.key == head_k) {
            Some(existing) => existing,
            None => {
                self.children.push(AxisNode {
                    key: head_k.clone(),
                    value: head_v.clone(),
                    children: Vec::new(),
                });
                self.children.last_mut().expect("child just pushed")
            }
        };
        child.insert(rest_k, rest_v);
    }

    fn sort_recursive(&mut self) {
        self.children
            .sort_by(|a, b| compare_values(&a.value, &b.value));
        for child in &mut self.children {
            child.sort_recursive();
        }
    }

    /// Depth-first flatten into `(key_prefix, AxisSlot)` entries: each leaf emits a full-depth
    /// path, and each non-leaf level `d < L - 1` appends a subtotal slot after its children unless
    /// `dims[d].suppress_subtotal` is set.
    fn flatten(
        &self,
        dims: &[&m::CrossTabDimension],
        periods: &[LabelPeriod],
        locale: &Locale,
        key_path: &mut Vec<String>,
        label_path: &mut Vec<String>,
        out: &mut Vec<(Vec<String>, crosstab::AxisSlot)>,
    ) {
        let levels = dims.len();
        let depth = key_path.len();
        for child in &self.children {
            let label = if dims[depth].suppress_label {
                String::new()
            } else {
                format_period_label(&child.value, locale, periods[depth])
            };
            key_path.push(child.key.clone());
            label_path.push(label);
            if depth + 1 == levels {
                out.push((
                    key_path.clone(),
                    crosstab::AxisSlot {
                        keys: key_path.clone(),
                        labels: label_path.clone(),
                        is_subtotal: false,
                        subtotal_level: None,
                    },
                ));
            } else {
                child.flatten(dims, periods, locale, key_path, label_path, out);
                if !dims[depth].suppress_subtotal {
                    let mut sub_labels = vec![String::new(); levels];
                    sub_labels[..=depth].clone_from_slice(&label_path[..=depth]);
                    sub_labels[depth + 1] = "Total".to_string();
                    out.push((
                        key_path.clone(),
                        crosstab::AxisSlot {
                            keys: key_path.clone(),
                            labels: sub_labels,
                            is_subtotal: true,
                            subtotal_level: Some(depth),
                        },
                    ));
                }
            }
            key_path.pop();
            label_path.pop();
        }
    }
}

/// Compute an `N`-row × `M`-column nested cross-tab pivot with intermediate subtotals and
/// `% of Sum` percentage measures.
///
/// For each detail row, every row and column dimension is evaluated (and temporally bucketed by
/// its [`period`](m::CrossTabDimension::period)) and folded into every `(row_prefix, col_prefix)`
/// accumulator (`0..=N` × `0..=M`) so every leaf cell, intermediate subtotal, and grand total
/// re-aggregates raw rows (exact for `Average`/`DistinctCount`, not just `Sum`). Sibling groups
/// at every axis level sort ascending by value. For single-level `1 × 1` cross-tabs, no
/// intermediate subtotals are emitted and the resulting [`crosstab::Grid`] is identical to the
/// single-dimension path.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn crosstab_pivot_multilevel(
    dataset: &Dataset,
    formulas: &FormulaRegistry,
    locale: &Locale,
    row_dims: &[&m::CrossTabDimension],
    col_dims: &[&m::CrossTabDimension],
    measures: &[m::CrossTabMeasure],
    measure_specs: &[Option<rpt_format_value::FormatSpec>],
    diag: Option<(&crate::DiagSink, &str)>,
) -> crosstab::Grid {
    crosstab_pivot_multilevel_rows(
        dataset.iter_detail_rows(),
        formulas,
        locale,
        row_dims,
        col_dims,
        measures,
        measure_specs,
        diag,
    )
}

/// Compute an `N`-row × `M`-column nested cross-tab pivot over `rows` (either the full dataset for
/// report-level bands or the enclosing group's rows for group-band cross-tabs).
#[allow(clippy::too_many_arguments)]
pub(crate) fn crosstab_pivot_multilevel_rows<'a>(
    rows: impl IntoIterator<Item = &'a Row>,
    formulas: &FormulaRegistry,
    locale: &Locale,
    row_dims: &[&m::CrossTabDimension],
    col_dims: &[&m::CrossTabDimension],
    measures: &[m::CrossTabMeasure],
    measure_specs: &[Option<rpt_format_value::FormatSpec>],
    diag: Option<(&crate::DiagSink, &str)>,
) -> crosstab::Grid {
    use std::collections::HashMap;

    let r_levels = row_dims.len();
    let c_levels = col_dims.len();
    if r_levels == 0 || c_levels == 0 {
        return crosstab::Grid::default();
    }

    let nm = measures.len().max(1);
    let new_accs = || vec![rpt_data::SummaryAccumulator::new(); nm];

    let mut row_tree = AxisNode {
        key: String::new(),
        value: Value::Null,
        children: Vec::new(),
    };
    let mut col_tree = AxisNode {
        key: String::new(),
        value: Value::Null,
        children: Vec::new(),
    };
    // Accumulators indexed by `(row_key_prefix, col_key_prefix)`.
    // Prefix length 0 is the grand total on that axis; `1..L` are intermediate subtotals; `L` is a
    // leaf bucket.
    let mut agg: HashMap<(Vec<String>, Vec<String>), Vec<rpt_data::SummaryAccumulator>> =
        HashMap::new();

    let resolve = |reference: &str, ctx: &rpt_data::DataContext| match diag {
        Some((sink, label)) => eval_field_ref_reported(reference, ctx, sink, label),
        None => eval_field_ref(reference, ctx),
    };
    for row in rows {
        let ctx = rpt_data::DataContext::new(row, formulas);
        let r_vals: Vec<Value> = row_dims
            .iter()
            .map(|d| rpt_data::date_bucket(resolve(&d.field_ref, &ctx), d.period))
            .collect();
        let c_vals: Vec<Value> = col_dims
            .iter()
            .map(|d| rpt_data::date_bucket(resolve(&d.field_ref, &ctx), d.period))
            .collect();
        let r_keys: Vec<String> = r_vals.iter().map(value_key).collect();
        let c_keys: Vec<String> = c_vals.iter().map(value_key).collect();
        let mvs: Vec<Value> = measures.iter().map(|m| resolve(&m.field, &ctx)).collect();

        row_tree.insert(&r_keys, &r_vals);
        col_tree.insert(&c_keys, &c_vals);

        for rl in 0..=r_levels {
            let rp = r_keys[..rl].to_vec();
            for cl in 0..=c_levels {
                let cp = c_keys[..cl].to_vec();
                let accs = agg.entry((rp.clone(), cp)).or_insert_with(new_accs);
                for (a, mv) in accs.iter_mut().zip(&mvs) {
                    a.fold(mv);
                }
            }
        }
    }

    row_tree.sort_recursive();
    col_tree.sort_recursive();

    let row_periods: Vec<LabelPeriod> = row_dims
        .iter()
        .map(|d| LabelPeriod::from_group(d.period))
        .collect();
    let col_periods: Vec<LabelPeriod> = col_dims
        .iter()
        .map(|d| LabelPeriod::from_group(d.period))
        .collect();

    let mut row_flat: Vec<(Vec<String>, crosstab::AxisSlot)> = Vec::new();
    row_tree.flatten(
        row_dims,
        &row_periods,
        locale,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut row_flat,
    );
    let mut col_flat: Vec<(Vec<String>, crosstab::AxisSlot)> = Vec::new();
    col_tree.flatten(
        col_dims,
        &col_periods,
        locale,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut col_flat,
    );

    let empty = new_accs();
    let grand_accs = agg.get(&(Vec::new(), Vec::new())).unwrap_or(&empty);
    let grand_nums: Vec<f64> = grand_accs
        .iter()
        .zip(measures)
        .map(|(a, meas)| {
            a.value(meas.operation)
                .and_then(|v| v.as_number())
                .unwrap_or(0.0)
        })
        .collect();

    let nf = locale.number_format();
    let fmt = move |accs: &[rpt_data::SummaryAccumulator]| -> String {
        accs.iter()
            .zip(measures)
            .enumerate()
            .map(|(idx, (a, meas))| {
                let raw = a
                    .value(meas.operation)
                    .and_then(|v| v.as_number())
                    .unwrap_or(0.0);
                if meas.is_percentage {
                    let denom = grand_nums.get(idx).copied().unwrap_or(0.0);
                    let pct = if denom.abs() > f64::EPSILON {
                        (raw / denom) * 100.0
                    } else {
                        0.0
                    };
                    if let Some(Some(spec)) = measure_specs.get(idx) {
                        let rendered =
                            crate::format::render_value(&Value::Number(pct), spec, locale);
                        return if rendered.ends_with('%') {
                            rendered
                        } else {
                            format!("{rendered}%")
                        };
                    }
                    return format!("{}%", rpt_format_value::format_number(pct, &nf));
                }
                if let Some(Some(spec)) = measure_specs.get(idx) {
                    return crate::format::render_value(&Value::Number(raw), spec, locale);
                }
                let mut f = nf.clone();
                if matches!(
                    meas.operation,
                    SummaryOperation::Count | SummaryOperation::DistinctCount
                ) {
                    f.decimals = 0;
                }
                rpt_format_value::format_number(raw, &f)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let cell_rows = row_flat
        .iter()
        .map(|(rp, _)| {
            col_flat
                .iter()
                .map(|(cp, _)| fmt(agg.get(&(rp.clone(), cp.clone())).unwrap_or(&empty)))
                .collect()
        })
        .collect();

    let row_totals = row_flat
        .iter()
        .map(|(rp, _)| fmt(agg.get(&(rp.clone(), Vec::new())).unwrap_or(&empty)))
        .collect();
    let col_totals = col_flat
        .iter()
        .map(|(cp, _)| fmt(agg.get(&(Vec::new(), cp.clone())).unwrap_or(&empty)))
        .collect();
    let grand_total = fmt(grand_accs);

    let slot_summary_label = |slot: &crosstab::AxisSlot| -> String {
        if let Some(level) = slot.subtotal_level {
            let prefix = slot.labels[..=level]
                .iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" / ");
            if prefix.is_empty() {
                "Total".to_string()
            } else {
                format!("{prefix} Total")
            }
        } else {
            slot.labels.last().cloned().unwrap_or_default()
        }
    };

    let row_headers = row_flat
        .iter()
        .map(|(_, s)| slot_summary_label(s))
        .collect();
    let col_headers = col_flat
        .iter()
        .map(|(_, s)| slot_summary_label(s))
        .collect();
    // Raw primary-measure numeric value for conditional formatting (`CurrentFieldValue`).
    let primary_val = |accs: &[rpt_data::SummaryAccumulator]| -> Value {
        let Some((a, meas)) = accs.first().zip(measures.first()) else {
            return Value::Null;
        };
        Value::Number(
            a.value(meas.operation)
                .and_then(|v| v.as_number())
                .unwrap_or(0.0),
        )
    };
    let cell_values = row_flat
        .iter()
        .map(|(rp, _)| {
            col_flat
                .iter()
                .map(|(cp, _)| primary_val(agg.get(&(rp.clone(), cp.clone())).unwrap_or(&empty)))
                .collect()
        })
        .collect();
    let row_total_values = row_flat
        .iter()
        .map(|(rp, _)| primary_val(agg.get(&(rp.clone(), Vec::new())).unwrap_or(&empty)))
        .collect();
    let col_total_values = col_flat
        .iter()
        .map(|(cp, _)| primary_val(agg.get(&(Vec::new(), cp.clone())).unwrap_or(&empty)))
        .collect();
    let grand_total_value = primary_val(grand_accs);
    let row_key_values = row_flat
        .iter()
        .map(|(_, s)| Value::Str(slot_summary_label(s)))
        .collect();
    let col_key_values = col_flat
        .iter()
        .map(|(_, s)| Value::Str(slot_summary_label(s)))
        .collect();
    let row_axis_paths: Vec<Vec<Value>> = row_flat
        .iter()
        .map(|(rp, s)| {
            s.labels
                .iter()
                .take(rp.len())
                .cloned()
                .map(Value::Str)
                .collect()
        })
        .collect();
    let col_axis_paths: Vec<Vec<Value>> = col_flat
        .iter()
        .map(|(cp, s)| {
            s.labels
                .iter()
                .take(cp.len())
                .cloned()
                .map(Value::Str)
                .collect()
        })
        .collect();
    let row_slots = row_flat.into_iter().map(|(_, s)| s).collect();
    let col_slots = col_flat.into_iter().map(|(_, s)| s).collect();

    crosstab::Grid {
        corner: String::new(),
        col_headers,
        row_headers,
        cells: cell_rows,
        row_totals,
        col_totals,
        grand_total,
        row_field: row_dims
            .last()
            .map(|d| d.field_ref.clone())
            .unwrap_or_default(),
        col_field: col_dims
            .last()
            .map(|d| d.field_ref.clone())
            .unwrap_or_default(),
        row_fields: row_dims.iter().map(|d| d.field_ref.clone()).collect(),
        col_fields: col_dims.iter().map(|d| d.field_ref.clone()).collect(),
        row_axis_paths,
        col_axis_paths,
        row_key_values,
        col_key_values,
        cell_values,
        row_total_values,
        col_total_values,
        grand_total_value,
        row_levels: r_levels,
        col_levels: c_levels,
        row_slots,
        col_slots,
        row_suppress_labels: row_dims.iter().map(|d| d.suppress_label).collect(),
        col_suppress_labels: col_dims.iter().map(|d| d.suppress_label).collect(),
    }
}

/// Build the `(category label, value)` series for a group chart. Fast path: one entry per dataset
/// group, the value taken from the group's summary of the charted field (else its first summary).
/// When the report carries no matching group section, fall back to building the chart's own
/// grouping from the detail rows (see [`chart_series_ungrouped`]).
pub(crate) fn chart_series(
    dataset: &Dataset,
    locale: &Locale,
    chart: &m::ChartObject,
) -> Vec<(String, f64)> {
    let field = chart
        .data_refs
        .first()
        .or_else(|| chart.definition.data_refs.first())
        .map(|r| inner_field(r));
    // The chart's aggregation operation is not surfaced as a declared summary field; it is named
    // in the data-axis title ("Sum of id" / "Count of …"), the data-value label, or the decoded
    // definition binding ("Sum ({t.f}, {g})").
    let op = chart_summary_op(&chart.definition.data_axis_title)
        .or_else(|| chart_summary_op(&chart.definition.data_label))
        .or_else(|| {
            chart
                .definition
                .data_refs
                .first()
                .and_then(|r| chart_summary_op(r))
        });
    // Fast path: the chart's category mirrors a report group section, so read one entry per group
    // instance. Kept byte-identical for already-grouped reports.
    let series: Vec<(String, f64)> = dataset
        .groups
        .iter()
        .filter_map(|g| {
            let label = group_category_label(g, locale);
            Some((label, chart_group_value(g, field.as_deref(), op)?))
        })
        .collect();
    if !series.is_empty() {
        return series;
    }
    // Fallback: the chart groups by its own "on change of" field, which need not match any report
    // group (e.g. a chart in the Report Header of an ungrouped report). Build the chart's own
    // category buckets from the detail rows.
    let Some(category_ref) = chart
        .category_refs
        .first()
        .or_else(|| chart.definition.category_refs.first())
    else {
        return series;
    };
    let period = chart_label_period(chart);
    chart_series_ungrouped(dataset, locale, category_ref, field.as_deref(), op, period)
}

/// Build the `(category label, value)` series for a cross-tab-bound chart
/// ([`m::ChartLayoutType::CrossTab`]).
///
/// Crystal cross-tab charts store no `category_refs` or `data_refs` of their own — they bind to a
/// [`m::CrossTabObject`] in the report (preferring the same section, then the immediately adjacent
/// section in the same area where Crystal inserts cross-tab charts, then the same area, then the
/// first cross-tab in the report). The charted dimension is selected by matching
/// [`m::ChartDefinition::group_axis_title`] against the cross-tab's non-empty column and row
/// dimensions (defaulting to the first non-empty column dimension, then row dimension), and the
/// measure is chosen from that cross-tab's own summary template fields (falling back to
/// [`m::crosstab_measures`]) matching `data_axis_title` / `data_label`. Categories are ordered
/// ascending by value to match Crystal's cross-tab axis ordering.
pub(crate) fn crosstab_chart_series(
    report: &m::Report,
    dataset: &Dataset,
    formulas: &FormulaRegistry,
    locale: &Locale,
    section_name: &str,
    chart: &m::ChartObject,
) -> Vec<(String, f64)> {
    use std::collections::HashMap;

    if chart.definition.layout_type != m::ChartLayoutType::CrossTab {
        return Vec::new();
    }
    let Some((sec, ct_obj, ct)) = find_crosstab_for_chart(report, section_name) else {
        return Vec::new();
    };
    let Some(dim) = pick_crosstab_dimension(ct, &chart.definition.group_axis_title) else {
        return Vec::new();
    };
    let measures = crosstab_chart_measures(report, sec, ct_obj, ct, locale);
    let Some(measure) = pick_crosstab_measure(
        &measures,
        &chart.definition.data_axis_title,
        &chart.definition.data_label,
    ) else {
        return Vec::new();
    };

    let mut order: Vec<String> = Vec::new();
    let mut buckets: HashMap<String, (Value, rpt_data::SummaryAccumulator)> = HashMap::new();
    for row in dataset.iter_detail_rows() {
        let ctx = rpt_data::DataContext::new(row, formulas);
        let raw_key = eval_field_ref(&dim.field_ref, &ctx);
        if matches!(raw_key, Value::Null) {
            continue;
        }
        let bucket = rpt_data::date_bucket(raw_key, dim.period);
        let key = value_key(&bucket);
        if !buckets.contains_key(&key) {
            order.push(key.clone());
            buckets.insert(key.clone(), (bucket, rpt_data::SummaryAccumulator::new()));
        }
        let val = eval_field_ref(&measure.field, &ctx);
        if let Some((_, acc)) = buckets.get_mut(&key) {
            acc.fold(&val);
        }
    }
    order.sort_by(|a, b| compare_values(&buckets[a].0, &buckets[b].0));
    let period = LabelPeriod::from_group(dim.period);
    order
        .into_iter()
        .filter_map(|k| buckets.remove(&k))
        .map(|(bucket, acc)| {
            let label = format_period_label(&bucket, locale, period);
            let value = acc
                .value(measure.operation)
                .and_then(|v| v.as_number())
                .map(finite)
                .unwrap_or(0.0);
            (label, value)
        })
        .collect()
}

/// Build the 2-D `(categories, series)` matrix for a cross-tab-bound chart subdivided across both
/// cross-tab axes (Crystal encodes `On change of` + `Subdivided by` as `"<cat> & <series>"` in
/// `group_axis_title`, e.g. `"@FiscalYear & name"`). Returns empty vectors when the chart is not
/// subdivided across two distinct dimensions so callers fall back to single-series
/// [`crosstab_chart_series`].
pub(crate) fn crosstab_chart_series_multi(
    report: &m::Report,
    dataset: &Dataset,
    formulas: &FormulaRegistry,
    locale: &Locale,
    section_name: &str,
    chart: &m::ChartObject,
) -> CategorySeries {
    use std::collections::HashMap;

    if chart.definition.layout_type != m::ChartLayoutType::CrossTab {
        return (Vec::new(), Vec::new());
    }
    let Some((cat_hint, series_hint)) = chart.definition.group_axis_title.split_once(" & ") else {
        return (Vec::new(), Vec::new());
    };
    let Some((sec, ct_obj, ct)) = find_crosstab_for_chart(report, section_name) else {
        return (Vec::new(), Vec::new());
    };
    let Some(cat_dim) = pick_crosstab_dimension(ct, cat_hint) else {
        return (Vec::new(), Vec::new());
    };
    let series_dim = pick_crosstab_dimension_excluding(ct, series_hint, &cat_dim.field_ref);
    let Some(series_dim) = series_dim else {
        return (Vec::new(), Vec::new());
    };
    let measures = crosstab_chart_measures(report, sec, ct_obj, ct, locale);
    let Some(measure) = pick_crosstab_measure(
        &measures,
        &chart.definition.data_axis_title,
        &chart.definition.data_label,
    ) else {
        return (Vec::new(), Vec::new());
    };

    let mut cat_order: Vec<String> = Vec::new();
    let mut cat_vals: HashMap<String, Value> = HashMap::new();
    let mut ser_order: Vec<String> = Vec::new();
    let mut ser_vals: HashMap<String, Value> = HashMap::new();
    let mut cells: HashMap<(String, String), rpt_data::SummaryAccumulator> = HashMap::new();

    for row in dataset.iter_detail_rows() {
        let ctx = rpt_data::DataContext::new(row, formulas);
        let raw_cat = eval_field_ref(&cat_dim.field_ref, &ctx);
        let raw_ser = eval_field_ref(&series_dim.field_ref, &ctx);
        if matches!(raw_cat, Value::Null) || matches!(raw_ser, Value::Null) {
            continue;
        }
        let cat_bucket = rpt_data::date_bucket(raw_cat, cat_dim.period);
        let ser_bucket = rpt_data::date_bucket(raw_ser, series_dim.period);
        let ck = value_key(&cat_bucket);
        let sk = value_key(&ser_bucket);
        if !cat_vals.contains_key(&ck) {
            cat_order.push(ck.clone());
            cat_vals.insert(ck.clone(), cat_bucket);
        }
        if !ser_vals.contains_key(&sk) {
            ser_order.push(sk.clone());
            ser_vals.insert(sk.clone(), ser_bucket);
        }
        let val = eval_field_ref(&measure.field, &ctx);
        cells.entry((ck, sk)).or_default().fold(&val);
    }

    cat_order.sort_by(|a, b| compare_values(&cat_vals[a], &cat_vals[b]));
    ser_order.sort_by(|a, b| compare_values(&ser_vals[a], &ser_vals[b]));

    let cat_period = LabelPeriod::from_group(cat_dim.period);
    let ser_period = LabelPeriod::from_group(series_dim.period);
    let categories: Vec<String> = cat_order
        .iter()
        .map(|ck| format_period_label(&cat_vals[ck], locale, cat_period))
        .collect();
    let series: Vec<ChartSeries> = ser_order
        .iter()
        .map(|sk| {
            let sname = format_period_label(&ser_vals[sk], locale, ser_period);
            let vals: Vec<f64> = cat_order
                .iter()
                .map(|ck| {
                    cells
                        .get(&(ck.clone(), sk.clone()))
                        .and_then(|acc| acc.value(measure.operation))
                        .and_then(|v| v.as_number())
                        .map(finite)
                        .unwrap_or(0.0)
                })
                .collect();
            (sname, vals)
        })
        .collect();

    (categories, series)
}

/// Resolve the measures belonging to a specific cross-tab (from its own decomposed template
/// summary fields when present, falling back to report-wide [`m::crosstab_measures`]).
fn crosstab_chart_measures(
    report: &m::Report,
    sec: &m::Section,
    ct_obj: &m::ReportObject,
    ct: &m::CrossTabObject,
    locale: &Locale,
) -> Vec<m::CrossTabMeasure> {
    if let Some(tpl) = crosstab::CrossTabTemplate::from_section(sec, ct_obj, ct, locale) {
        let own: Vec<m::CrossTabMeasure> = tpl
            .measures
            .into_iter()
            .filter(|meas| !meas.field.is_empty())
            .collect();
        if !own.is_empty() {
            return own;
        }
    }
    m::crosstab_measures(report)
        .into_iter()
        .filter(|meas| !meas.field.is_empty())
        .collect()
}

/// Locate the [`m::CrossTabObject`] a cross-tab chart binds to:
/// 1. Same section (`section_name`),
/// 2. Immediately following section in the same area (Crystal's "Insert Cross-Tab Chart" inserts a
///    dedicated section directly above the cross-tab),
/// 3. Immediately preceding section in the same area,
/// 4. Any other section in the same area,
/// 5. First cross-tab anywhere in the report.
fn find_crosstab_for_chart<'a>(
    report: &'a m::Report,
    section_name: &str,
) -> Option<(&'a m::Section, &'a m::ReportObject, &'a m::CrossTabObject)> {
    let first_ct_in = |sec: &'a m::Section| {
        sec.objects.iter().find_map(|obj| match &obj.kind {
            m::ReportObjectKind::CrossTab(ct) => Some((sec, obj, ct)),
            _ => None,
        })
    };
    for area in &report.report_definition.areas {
        if let Some(idx) = area.sections.iter().position(|s| s.name == section_name) {
            if let Some(hit) = first_ct_in(&area.sections[idx]) {
                return Some(hit);
            }
            if let Some(next_sec) = area.sections.get(idx + 1) {
                if let Some(hit) = first_ct_in(next_sec) {
                    return Some(hit);
                }
            }
            if idx > 0 {
                if let Some(hit) = first_ct_in(&area.sections[idx - 1]) {
                    return Some(hit);
                }
            }
            for sec in &area.sections {
                if let Some(hit) = first_ct_in(sec) {
                    return Some(hit);
                }
            }
        }
    }
    for area in &report.report_definition.areas {
        for sec in &area.sections {
            if let Some(hit) = first_ct_in(sec) {
                return Some(hit);
            }
        }
    }
    None
}

/// Pick a second distinct cross-tab dimension (used for the `Subdivided by` series axis of a
/// cross-tab chart), matching `axis_title` against dimensions other than `exclude_field` and
/// falling back to the first remaining non-empty row then column dimension.
fn pick_crosstab_dimension_excluding<'a>(
    ct: &'a m::CrossTabObject,
    axis_title: &str,
    exclude_field: &str,
) -> Option<&'a m::CrossTabDimension> {
    let dims = || {
        ct.rows
            .iter()
            .chain(ct.columns.iter())
            .filter(|d| !d.field_ref.is_empty() && d.field_ref != exclude_field)
    };
    let want = axis_title.trim();
    if !want.is_empty() {
        if let Some(matched) = dims().find(|d| field_matches(&d.field_ref, want)) {
            return Some(matched);
        }
    }
    dims().next()
}

/// Pick the cross-tab dimension charted on the category axis: match `axis_title` against non-empty
/// column then row dimensions (exact or last `.`-segment), falling back to the first non-empty
/// column dimension, then the first non-empty row dimension.
fn pick_crosstab_dimension<'a>(
    ct: &'a m::CrossTabObject,
    axis_title: &str,
) -> Option<&'a m::CrossTabDimension> {
    let dims = || {
        ct.columns
            .iter()
            .chain(ct.rows.iter())
            .filter(|d| !d.field_ref.is_empty())
    };
    let want = axis_title.trim();
    if !want.is_empty() {
        if let Some(matched) = dims().find(|d| field_matches(&d.field_ref, want)) {
            return Some(matched);
        }
    }
    dims().next()
}

/// Pick the cross-tab measure matching the chart's value-axis title or data label (preferring an
/// operation + field match, then a field match, then the first measure).
fn pick_crosstab_measure<'a>(
    measures: &'a [m::CrossTabMeasure],
    data_axis_title: &str,
    data_label: &str,
) -> Option<&'a m::CrossTabMeasure> {
    for hint in [data_axis_title, data_label] {
        if hint.trim().is_empty() {
            continue;
        }
        let want_op = chart_summary_op(hint);
        let want_field = inner_field(hint);
        if !want_field.is_empty() {
            if let Some(op) = want_op {
                if let Some(m) = measures
                    .iter()
                    .find(|m| m.operation == op && field_matches(&m.field, &want_field))
                {
                    return Some(m);
                }
            }
            if let Some(m) = measures
                .iter()
                .find(|m| field_matches(&m.field, &want_field))
            {
                return Some(m);
            }
        }
    }
    measures.first()
}

/// Build the categories and per-series values for a multi-series chart: the categories are the
/// dataset groups, and each data binding is one series carrying its value in every category (the
/// binding's own summary operation over each group's rows). Returns `(categories, series)` where
/// each series is `(name, value-per-category)`.
pub(crate) fn chart_series_multi(
    dataset: &Dataset,
    locale: &Locale,
    chart: &m::ChartObject,
) -> CategorySeries {
    // A chart bound to a SECOND category ("on change of") dimension with a single value field draws
    // one series per distinct secondary value (the series/z axis), each carrying the value per primary
    // category — not one series per value field. Takes precedence over the value-field path below.
    if let Some(res) = chart_series_second_group(dataset, locale, chart) {
        return res;
    }
    let chart_op = chart_summary_op(&chart.definition.data_axis_title)
        .or_else(|| chart_summary_op(&chart.definition.data_label));
    let from_def = chart.data_refs.is_empty();
    let effective_data = if !from_def {
        &chart.data_refs
    } else {
        &chart.definition.data_refs
    };
    let effective_cats = if !chart.category_refs.is_empty() {
        &chart.category_refs
    } else {
        &chart.definition.category_refs
    };
    // Definition fallback bindings use RAS function syntax (`Count ({t.f}, {g})`), whereas runtime
    // `chart.data_refs` use `"Sum of …"` — keep populated bindings byte-identical and only decode
    // RAS call syntax when falling back to `chart.definition.data_refs`.
    let parse_binding = |r: &str| -> (String, Option<SummaryOperation>) {
        if from_def {
            let trimmed = r.trim();
            let field = brace_groups(trimmed)
                .next()
                .map(|g| strip_braces(g).to_string())
                .unwrap_or_else(|| inner_field(trimmed));
            let op = chart_summary_op(trimmed).or_else(|| {
                let (op, _) = trimmed.split_once('(')?;
                (!op.trim().starts_with('{'))
                    .then(|| chart_summary_op(&format!("{} of ", op.trim())))
                    .flatten()
            });
            (field, op.or(chart_op))
        } else {
            (inner_field(r), chart_summary_op(r).or(chart_op))
        }
    };
    // Fast path: the report groups mirror the chart category. Kept byte-identical when populated.
    if !dataset.groups.is_empty() {
        let categories: Vec<String> = dataset
            .groups
            .iter()
            .map(|g| group_category_label(g, locale))
            .collect();
        let series: Vec<(String, Vec<f64>)> = effective_data
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let field = inner_field(r);
                let op = chart_summary_op(r)
                    .or_else(|| {
                        chart
                            .definition
                            .data_refs
                            .get(i)
                            .and_then(|d| chart_summary_op(d))
                    })
                    .or(chart_op)
                    .or(Some(SummaryOperation::Sum));
                let vals = dataset
                    .groups
                    .iter()
                    .map(|g| chart_group_value(g, Some(&field), op).unwrap_or(0.0))
                    .collect();
                (field, vals)
            })
            .collect();
        return (categories, series);
    }
    // Fallback: build the chart's own category buckets from the detail rows, one value per data
    // binding (matching the single-series [`chart_series_ungrouped`] path).
    let Some(category_ref) = effective_cats.first() else {
        return (Vec::new(), Vec::new());
    };
    let buckets = chart_category_buckets(dataset, locale, category_ref, chart_label_period(chart));
    let categories: Vec<String> = buckets.iter().map(|(label, _)| label.clone()).collect();
    let series: Vec<(String, Vec<f64>)> = effective_data
        .iter()
        .map(|r| {
            let (field, op) = parse_binding(r);
            let op = op.unwrap_or(SummaryOperation::Sum);
            let vals = buckets
                .iter()
                .map(|(_, rows)| {
                    let mut acc = rpt_data::SummaryAccumulator::new();
                    for row in rows {
                        if let Some(v) = row.get(&field) {
                            acc.fold(v);
                        }
                    }
                    acc.value(op)
                        .and_then(|v| v.as_number())
                        .map(finite)
                        .unwrap_or(0.0)
                })
                .collect();
            (field, vals)
        })
        .collect();
    (categories, series)
}

/// Build the categories and per-series values for a chart carrying a **second** category dimension
/// (a primary "on change of" on the category axis and a secondary one on the series/z axis) and a
/// single value field. Falls back to [`ChartDefinition::category_refs`](m::ChartDefinition::category_refs)
/// / [`ChartDefinition::data_refs`](m::ChartDefinition::data_refs) when the top-level bindings are
/// empty (group-layout charts), and returns `None` when fewer than two category dimensions or more
/// than one value binding exist.
///
/// The primary dimension (`cats[0]`) forms the categories (temporal-bucketed using the chart's decoded
/// period or the matching report group's `date_condition`), the secondary (`cats[1]`) forms one series
/// per distinct value, and each cell aggregates the value field over the detail rows matching that
/// `(primary, secondary)` pair with the chart's summary operation.
fn chart_series_second_group(
    dataset: &Dataset,
    locale: &Locale,
    chart: &m::ChartObject,
) -> Option<CategorySeries> {
    use std::collections::HashMap;
    let cats = if !chart.category_refs.is_empty() {
        &chart.category_refs
    } else {
        &chart.definition.category_refs
    };
    let datas = if !chart.data_refs.is_empty() {
        &chart.data_refs
    } else {
        &chart.definition.data_refs
    };
    if cats.len() < 2 || datas.len() != 1 {
        return None;
    }
    let primary = inner_field(&cats[0]);
    let secondary = inner_field(&cats[1]);
    let value_field = inner_field(&datas[0]);
    let op = chart_summary_op(&datas[0])
        .or_else(|| {
            chart
                .definition
                .data_refs
                .first()
                .and_then(|d| chart_summary_op(d))
        })
        .or_else(|| chart_summary_op(&chart.definition.data_axis_title))
        .or_else(|| chart_summary_op(&chart.definition.data_label))
        .unwrap_or(SummaryOperation::Sum);
    let period = if chart.definition.category_period.is_some() {
        chart_label_period(chart)
    } else if let Some(group_cond) = dataset
        .groups
        .iter()
        .find(|g| field_matches(&g.condition_field, &primary))
        .and_then(|g| g.date_condition)
    {
        LabelPeriod::from_group(Some(group_cond))
    } else {
        chart_label_period(chart)
    };

    // Ordered-distinct primary categories (temporal-bucketed, sorted like `chart_category_buckets`)
    // and distinct secondary series, with a per-(primary, secondary) aggregator.
    let mut prim_order: Vec<String> = Vec::new();
    let mut prim_vals: HashMap<String, Value> = HashMap::new();
    let mut prim_temporal = false;
    let mut sec_order: Vec<String> = Vec::new();
    let mut sec_vals: HashMap<String, Value> = HashMap::new();
    let mut cells: HashMap<(String, String), rpt_data::SummaryAccumulator> = HashMap::new();

    for row in dataset.iter_detail_rows() {
        let (Some(praw), Some(sraw)) = (row.get(&primary), row.get(&secondary)) else {
            continue;
        };
        let pb = rpt_data::date_bucket(praw.clone(), period.group_condition());
        prim_temporal |= matches!(pb, Value::Date(_) | Value::DateTime(..) | Value::Time(_));
        let pk = value_key(&pb);
        if !prim_vals.contains_key(&pk) {
            prim_order.push(pk.clone());
            prim_vals.insert(pk.clone(), pb);
        }
        let sk = value_key(sraw);
        if !sec_vals.contains_key(&sk) {
            sec_order.push(sk.clone());
            sec_vals.insert(sk.clone(), sraw.clone());
        }
        if let Some(v) = row.get(&value_field) {
            cells.entry((pk, sk)).or_default().fold(v);
        }
    }
    if prim_order.is_empty() || sec_order.is_empty() {
        return None;
    }
    if prim_temporal {
        prim_order.sort_by(|a, b| compare_values(&prim_vals[a], &prim_vals[b]));
    }
    // Group-layout fallback charts carry no explicit grid category order; sort ascending to match the
    // report group's secondary series ordering without disturbing charts that populate `category_refs`.
    if chart.category_refs.is_empty() {
        sec_order.sort_by(|a, b| compare_values(&sec_vals[a], &sec_vals[b]));
    }
    let categories: Vec<String> = prim_order
        .iter()
        .map(|k| format_period_label(&prim_vals[k], locale, period))
        .collect();
    let series: Vec<(String, Vec<f64>)> = sec_order
        .iter()
        .map(|sk| {
            // The secondary dimension is not period-bucketed (only the primary axis is), so its
            // series name is the raw value through the locale default.
            let name = crate::format::render_value_default(&sec_vals[sk], locale);
            let vals = prim_order
                .iter()
                .map(|pk| {
                    cells
                        .get(&(pk.clone(), sk.clone()))
                        .and_then(|a| a.value(op))
                        .and_then(|v| v.as_number())
                        .map(finite)
                        .unwrap_or(0.0)
                })
                .collect();
            (name, vals)
        })
        .collect();
    Some((categories, series))
}

/// Build one [`crosstab`]-free [`crate::chart::StockPoint`] per category: high = the category's
/// maximum of the first value binding, low = the minimum of the second (or first). The OHLC subtype
/// (`graph_subtype == 101`, or four value bindings) additionally carries open/close ticks — from the
/// third/fourth bindings when present, else the low/high ends. Uses the report groups when they
/// mirror the chart category, else the chart's own "on change of" buckets.
pub(crate) fn chart_stock_series(
    dataset: &Dataset,
    locale: &Locale,
    chart: &m::ChartObject,
) -> Vec<crate::chart::StockPoint> {
    let data_refs = if !chart.data_refs.is_empty() {
        &chart.data_refs
    } else {
        &chart.definition.data_refs
    };
    let cat_refs = if !chart.category_refs.is_empty() {
        &chart.category_refs
    } else {
        &chart.definition.category_refs
    };
    let ohlc = chart.definition.graph_subtype == 101 || data_refs.len() >= 4;
    let hi_f = data_refs.first().map(|r| inner_field(r));
    let lo_f = data_refs
        .get(1)
        .or_else(|| data_refs.first())
        .map(|r| inner_field(r));
    let open_f = data_refs.get(2).map(|r| inner_field(r));
    let close_f = data_refs.get(3).map(|r| inner_field(r));
    let agg = |field: &Option<String>, rows: &[&Row], op: SummaryOperation| -> Option<f64> {
        let f = field.as_ref()?;
        let mut acc = rpt_data::SummaryAccumulator::new();
        for r in rows {
            if let Some(v) = r.get(f) {
                acc.fold(v);
            }
        }
        acc.value(op).and_then(|v| v.as_number()).map(finite)
    };
    let build = |label: String, rows: &[&Row]| -> Option<crate::chart::StockPoint> {
        let high = agg(&hi_f, rows, SummaryOperation::Maximum)?;
        let low = agg(&lo_f, rows, SummaryOperation::Minimum)?;
        let (open, close) = if ohlc {
            // Only emit open/close ticks when explicit 3rd/4th bindings are present; fabricating
            // ticks from `low`/`high` on a 2-binding OHLC chart turns every flat single-row slot
            // into a spurious horizontal dash.
            (
                agg(&open_f, rows, SummaryOperation::Minimum),
                agg(&close_f, rows, SummaryOperation::Maximum),
            )
        } else {
            (None, None)
        };
        Some(crate::chart::StockPoint {
            label,
            high,
            low,
            open,
            close,
        })
    };
    // Fast path: the report groups mirror the chart category.
    if !dataset.groups.is_empty() {
        return dataset
            .groups
            .iter()
            .filter_map(|g| {
                let rows = group_rows(g);
                build(group_category_label(g, locale), &rows)
            })
            .collect();
    }
    // Fallback: bucket the detail rows on the chart's own "on change of" category.
    let Some(cref) = cat_refs.first() else {
        return Vec::new();
    };
    chart_category_buckets(dataset, locale, cref, chart_label_period(chart))
        .into_iter()
        .filter_map(|(label, rows)| build(label, &rows))
        .collect()
}

/// Build [`crate::chart::GanttBar`]s from `start_ref`/`end_ref` bindings over `rows` (the active
/// enclosing group's rows when placed in a group header/footer, or all dataset detail rows at
/// report scope), normalizing each span so `start <= end`. Supports both date-typed
/// (`Date`/`DateTime`) and numeric-offset endpoints, and both per-record Gantt charts (raw fields)
/// and grouped-summary Gantt charts (e.g. `Minimum ({@StartDayOffset}, {@Project})`,
/// `Maximum ({@EndDayOffset}, {@Project})`).
pub(crate) fn chart_gantt_series_rows(
    rows: &[&Row],
    params: &rpt_data::Parameters,
    formulas: &FormulaRegistry,
    locale: &Locale,
    chart: &m::ChartObject,
    start_ref: &str,
    end_ref: &str,
) -> (Vec<crate::chart::GanttBar>, crate::chart::GanttAxisKind) {
    let start = inner_field(start_ref);
    let end = inner_field(end_ref);
    let cat_field = chart
        .category_refs
        .first()
        .or_else(|| chart.definition.category_refs.first())
        .map(|r| inner_field(r));
    let is_summary_binding = |raw: &str| {
        let low = raw.trim().to_ascii_lowercase();
        low.starts_with("min")
            || low.starts_with("max")
            || low.starts_with("avg")
            || low.starts_with("average")
            || low.starts_with("sum")
    };
    let grouped =
        cat_field.is_some() && (is_summary_binding(start_ref) || is_summary_binding(end_ref));

    let mut saw_date = false;
    let endpoint = |v: &Value, saw_date: &mut bool| -> Option<f64> {
        if let Some(d) = value_to_days(v) {
            *saw_date = true;
            return Some(d);
        }
        v.as_number().filter(|n| n.is_finite())
    };
    let resolve = |r: &Row, field: &str| -> Value {
        let ctx = rpt_data::DataContext::new(r, formulas).with_params(params);
        eval_field_ref(field, &ctx)
    };

    if grouped {
        let cat = cat_field.as_deref().unwrap_or("");
        let mut order: Vec<String> = Vec::new();
        let mut spans: std::collections::HashMap<String, (f64, f64)> =
            std::collections::HashMap::new();
        for (i, r) in rows.iter().enumerate() {
            let sv = resolve(r, &start);
            let ev = resolve(r, &end);
            let s = endpoint(&sv, &mut saw_date);
            let e = endpoint(&ev, &mut saw_date);
            let (s, e) = match (s, e) {
                (Some(s), Some(e)) => (s.min(e), s.max(e)),
                (Some(s), None) => (s, s),
                (None, Some(e)) => (e, e),
                (None, None) => continue,
            };
            let cv = resolve(r, cat);
            let label = if matches!(cv, Value::Null) {
                (i + 1).to_string()
            } else {
                crate::format::render_value_default(&cv, locale)
            };
            spans
                .entry(label.clone())
                .and_modify(|(lo, hi)| {
                    *lo = lo.min(s);
                    *hi = hi.max(e);
                })
                .or_insert_with(|| {
                    order.push(label);
                    (s, e)
                });
        }
        let bars = order
            .into_iter()
            .filter_map(|label| {
                let (s, e) = spans.get(&label).copied()?;
                Some(crate::chart::GanttBar {
                    label,
                    start: s,
                    end: e,
                })
            })
            .collect();
        let axis = if saw_date {
            crate::chart::GanttAxisKind::Date
        } else {
            crate::chart::GanttAxisKind::Numeric
        };
        return (bars, axis);
    }

    let bars = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let sv = resolve(r, &start);
            let ev = resolve(r, &end);
            let s = endpoint(&sv, &mut saw_date);
            let e = endpoint(&ev, &mut saw_date);
            // Draw a bar whenever at least one endpoint is usable; a missing endpoint collapses to
            // the other (a zero-width marker at the known instant).
            let (s, e) = match (s, e) {
                (Some(s), Some(e)) => (s.min(e), s.max(e)),
                (Some(s), None) => (s, s),
                (None, Some(e)) => (e, e),
                (None, None) => return None,
            };
            let label = match &cat_field {
                Some(f) => {
                    let cv = resolve(r, f);
                    if matches!(cv, Value::Null) {
                        (i + 1).to_string()
                    } else {
                        crate::format::render_value_default(&cv, locale)
                    }
                }
                None => (i + 1).to_string(),
            };
            Some(crate::chart::GanttBar {
                label,
                start: s,
                end: e,
            })
        })
        .collect();
    let axis = if saw_date {
        crate::chart::GanttAxisKind::Date
    } else {
        crate::chart::GanttAxisKind::Numeric
    };
    (bars, axis)
}

/// Aggregate `(region_label, value)` pairs for a geographic [`m::MapObject`] over `rows` (the
/// active enclosing group's rows when placed in a group band, or all detail rows at report scope).
/// Uses `map.geographic_field` (falling back to `map.category_refs[0]`) as the region key, and
/// sums `map.data_refs[0]` per region (or counts rows when `data_refs` is empty).
pub(crate) fn map_series_rows(
    rows: &[&Row],
    params: &rpt_data::Parameters,
    formulas: &FormulaRegistry,
    locale: &Locale,
    map: &m::MapObject,
) -> Vec<(String, f64)> {
    let geo_ref = if !map.geographic_field.is_empty() {
        Some(inner_field(&map.geographic_field))
    } else {
        map.category_refs.first().map(|r| inner_field(r))
    };
    let Some(geo_field) = geo_ref else {
        return Vec::new();
    };
    let val_field = map.data_refs.first().map(|r| inner_field(r));
    let mut totals: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for r in rows {
        let ctx = rpt_data::DataContext::new(r, formulas).with_params(params);
        let gv = eval_field_ref(&geo_field, &ctx);
        if matches!(gv, Value::Null) {
            continue;
        }
        let key = crate::format::render_value_default(&gv, locale);
        let key = key.trim().to_string();
        if key.is_empty() {
            continue;
        }
        let add = match &val_field {
            Some(vf) => eval_field_ref(vf, &ctx)
                .as_number()
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            None => 1.0,
        };
        *totals.entry(key).or_insert(0.0) += add;
    }
    totals.into_iter().collect()
}

/// Extract the bare field reference from a chart data binding: `"Sum of {Table.field}"` /
/// `"Sum ({Table.field}, {Group.field})"` / `"{Table.field}"` / `"Table.field"` → `"Table.field"`.
pub(crate) fn inner_field(data_ref: &str) -> String {
    let s = data_ref.trim();
    if let Some(first_group) = brace_groups(s).next() {
        return strip_braces(first_group).to_string();
    }
    let s = s.split_once(" of ").map(|(_, r)| r).unwrap_or(s);
    strip_braces(s).to_string()
}

/// Whether a summary's field reference matches the wanted field (exact, or same trailing
/// `.`-segment — `"Orders.Amount"` matches `"Amount"`).
fn field_matches(field: &str, want: &str) -> bool {
    let f = strip_braces(field);
    f == want || last_segment(f).eq_ignore_ascii_case(last_segment(want))
}

/// The chart's value for one group: a declared group summary of the charted field if present (so the
/// chart agrees with the section formatter), else the chart's own operation computed over the group's
/// rows, else the group's first summary (legacy fallback).
fn chart_group_value(
    g: &GroupInstance,
    field: Option<&str>,
    op: Option<SummaryOperation>,
) -> Option<f64> {
    if let Some(f) = field {
        if let Some(s) = g.summaries.iter().find(|s| field_matches(&s.field, f)) {
            return s.value.as_number().map(finite);
        }
    }
    if let (Some(f), Some(op)) = (field, op) {
        let mut acc = rpt_data::SummaryAccumulator::new();
        collect_group_values(g, f, &mut acc);
        if let Some(v) = acc.value(op).and_then(|v| v.as_number()) {
            return Some(finite(v));
        }
    }
    g.summaries
        .first()
        .and_then(|s| s.value.as_number())
        .map(finite)
}

/// Sanitize a plotted value: a non-finite (NaN/±Inf) result — e.g. from a divide-by-zero formula or
/// an empty statistical summary — folds to `0.0` so no chart geometry is ever computed from NaN/Inf.
/// A finite value (including extreme magnitudes) passes through unchanged.
fn finite(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Every detail row under `g`, recursing into subgroups and hierarchical children — the flat row
/// set a per-category chart or group-scoped cross-tab aggregates its bound fields over.
pub(crate) fn group_rows(g: &GroupInstance) -> Vec<&Row> {
    let mut out: Vec<&Row> = g.details.iter().collect();
    for sub in &g.subgroups {
        out.extend(group_rows(sub));
    }
    for child in &g.hierarchy_children {
        out.extend(group_rows(child));
    }
    out
}

/// Fold every detail row's `field` value under `g` (recursing into subgroups) into `acc`.
fn collect_group_values(g: &GroupInstance, field: &str, acc: &mut rpt_data::SummaryAccumulator) {
    for row in &g.details {
        if let Some(v) = row.get(field) {
            acc.fold(v);
        }
    }
    for sub in &g.subgroups {
        collect_group_values(sub, field, acc);
    }
}

/// Build the `(category label, value)` series for a chart whose own category is independent of the
/// report grouping: bucket the dataset's detail rows on the chart's "on change of" field and
/// aggregate the data field per bucket with the chart's summary operation (defaulting to `Sum`).
pub(crate) fn chart_series_ungrouped(
    dataset: &Dataset,
    locale: &Locale,
    category_ref: &str,
    field: Option<&str>,
    op: Option<SummaryOperation>,
    period: LabelPeriod,
) -> Vec<(String, f64)> {
    let op = op.unwrap_or(SummaryOperation::Sum);
    chart_category_buckets(dataset, locale, category_ref, period)
        .into_iter()
        .map(|(label, rows)| {
            let mut acc = rpt_data::SummaryAccumulator::new();
            for row in rows {
                match field {
                    // Fold the data field per row for the operation's aggregate.
                    Some(f) => {
                        if let Some(v) = row.get(f) {
                            acc.fold(v);
                        }
                    }
                    // No data binding: count the rows falling in the bucket.
                    None => acc.fold(&Value::Number(1.0)),
                }
            }
            let value = acc
                .value(op)
                .and_then(|v| v.as_number())
                .map(finite)
                .unwrap_or(0.0);
            (label, value)
        })
        .collect()
}

/// Partition a dataset's detail rows into ordered category buckets on `category_ref`, for charts whose
/// "on change of" category is independent of the report grouping. A temporal category buckets by the
/// chart's decoded [`LabelPeriod`] (its [`group_condition`](LabelPeriod::group_condition)); every
/// other category buckets by exact value. Ordered temporally-ascending for a date category, else in
/// first-seen order.
fn chart_category_buckets<'a>(
    dataset: &'a Dataset,
    locale: &Locale,
    category_ref: &str,
    period: LabelPeriod,
) -> Vec<(String, Vec<&'a Row>)> {
    use std::collections::HashMap;
    let cat = inner_field(category_ref);
    let mut order: Vec<String> = Vec::new();
    let mut buckets: HashMap<String, (Value, Vec<&Row>)> = HashMap::new();
    let mut temporal = false;
    for row in dataset.iter_detail_rows() {
        let Some(raw) = row.get(&cat) else { continue };
        let bucket = rpt_data::date_bucket(raw.clone(), period.group_condition());
        temporal |= matches!(
            bucket,
            Value::Date(_) | Value::DateTime(..) | Value::Time(_)
        );
        let key = value_key(&bucket);
        if !buckets.contains_key(&key) {
            order.push(key.clone());
            buckets.insert(key.clone(), (bucket, Vec::new()));
        }
        buckets
            .get_mut(&key)
            .expect("bucket just inserted")
            .1
            .push(row);
    }
    if temporal {
        order.sort_by(|a, b| compare_values(&buckets[a].0, &buckets[b].0));
    }
    order
        .into_iter()
        .filter_map(|k| buckets.remove(&k))
        .map(|(bucket, rows)| (format_period_label(&bucket, locale, period), rows))
        .collect()
}

/// The engine's compact (no-leading-zero) date style for a temporal bucket label, keyed per period
/// by [`LabelPeriod::date_style`]. Distinct from a field's system short-date default, which
/// zero-pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DateLabelStyle {
    /// `YYYY` — a year-granular bucket (annual).
    Year,
    /// `M/YYYY` (e.g. "1/2024") — a month-granular bucket (monthly; quarterly/semi-annually roll to
    /// their start month).
    MonthYear,
    /// `M/d/YYYY` (e.g. "1/7/2024") — a day-granular bucket (daily/weekly; semi-monthly).
    MonthDayYear,
}

impl DateLabelStyle {
    fn render(self, year: i32, month: u8, day: u8) -> String {
        match self {
            Self::Year => format!("{year}"),
            Self::MonthYear => format!("{month}/{year}"),
            Self::MonthDayYear => format!("{month}/{day}/{year}"),
        }
    }
}

/// The period a temporal category axis buckets and labels at — the render-side vocabulary shared by
/// the chart path (from a decoded [`m::ChartCategoryPeriod`]) and the cross-tab path (from a
/// [`m::GroupCondition`]). Matched exhaustively so every period has an explicit, intentional bucket
/// grain and label style rather than a string catch-all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabelPeriod {
    Daily,
    Weekly,
    /// Bucketed on fortnight-aligned two-week boundaries ([`m::GroupCondition::BiWeekly`]) and
    /// labelled by day. A genuinely biweekly category axis is decoded and honoured as such.
    Biweekly,
    Semimonthly,
    Monthly,
    Quarterly,
    SemiAnnually,
    Annually,
    /// A non-date grouping (a boolean/time report group, or a discrete cross-tab dimension) — labelled
    /// through the locale default, never a date style.
    NonDate,
}

impl LabelPeriod {
    /// The chart category period from the decoded [`m::ChartCategoryPeriod`]; ordinal `0` (`None`)
    /// is Crystal's daily/raw-value sentinel (monthly is explicitly encoded as ordinal `4`), so
    /// date axes with `None` bucket daily while non-date values ignore date bucketing.
    fn from_chart(period: Option<m::ChartCategoryPeriod>) -> Self {
        use m::ChartCategoryPeriod as P;
        match period {
            Some(P::Daily) | None => Self::Daily,
            Some(P::Weekly) => Self::Weekly,
            Some(P::Biweekly) => Self::Biweekly,
            Some(P::Semimonthly) => Self::Semimonthly,
            Some(P::Monthly) => Self::Monthly,
            Some(P::Quarterly) => Self::Quarterly,
            Some(P::SemiAnnually) => Self::SemiAnnually,
            Some(P::Annually) => Self::Annually,
        }
    }

    /// The label period for a grouping condition — a cross-tab dimension's, or a report group's as
    /// carried on its [`GroupInstance`]. A non-date (boolean/time) condition or a discrete
    /// (unbucketed) group is [`NonDate`](Self::NonDate).
    pub(crate) fn from_group(cond: Option<m::GroupCondition>) -> Self {
        use m::GroupCondition as G;
        match cond {
            Some(G::Daily) => Self::Daily,
            Some(G::Weekly) => Self::Weekly,
            Some(G::BiWeekly) => Self::Biweekly,
            Some(G::SemiMonthly) => Self::Semimonthly,
            Some(G::Monthly) => Self::Monthly,
            Some(G::Quarterly) => Self::Quarterly,
            Some(G::SemiAnnually) => Self::SemiAnnually,
            Some(G::Annually) => Self::Annually,
            _ => Self::NonDate,
        }
    }

    /// The bucketing condition the date bucketer groups rows by. `None` leaves values un-bucketed (a
    /// non-date period).
    fn group_condition(self) -> Option<m::GroupCondition> {
        use m::GroupCondition as G;
        Some(match self {
            Self::Daily => G::Daily,
            Self::Weekly => G::Weekly,
            Self::Biweekly => G::BiWeekly,
            Self::Semimonthly => G::SemiMonthly,
            Self::Monthly => G::Monthly,
            Self::Quarterly => G::Quarterly,
            Self::SemiAnnually => G::SemiAnnually,
            Self::Annually => G::Annually,
            Self::NonDate => return None,
        })
    }

    /// The date label style for this period, or `None` for a non-date period (labelled through the
    /// locale default). Each style is the engine's own, read off its PDF for every period: the four
    /// day-granular periods print the full `M/d/YYYY` (including a bucket that lands on the 1st),
    /// the three month-granular ones drop the day for `M/YYYY`, and an annual bucket prints the bare
    /// year.
    fn date_style(self) -> Option<DateLabelStyle> {
        Some(match self {
            Self::Daily | Self::Weekly | Self::Biweekly | Self::Semimonthly => {
                DateLabelStyle::MonthDayYear
            }
            Self::Monthly | Self::Quarterly | Self::SemiAnnually => DateLabelStyle::MonthYear,
            Self::Annually => DateLabelStyle::Year,
            Self::NonDate => return None,
        })
    }
}

/// The chart's category [`LabelPeriod`], resolved from the decoded [`m::ChartCategoryPeriod`].
fn chart_label_period(chart: &m::ChartObject) -> LabelPeriod {
    LabelPeriod::from_chart(chart.definition.category_period)
}

/// Format a temporal category label for the bucketing `period` in the engine's compact
/// (no-leading-zero) category-axis date style ([`DateLabelStyle`]). Non-temporal values, and a
/// non-date period, format through the locale default.
fn format_period_label(bucket: &Value, locale: &Locale, period: LabelPeriod) -> String {
    let (year, month, day) = match bucket {
        Value::Date(d) => (d.year, d.month, d.day),
        Value::DateTime(d, _) => (d.year, d.month, d.day),
        other => return crate::format::render_value_default(other, locale),
    };
    match period.date_style() {
        Some(style) => style.render(year, month, day),
        None => crate::format::render_value_default(bucket, locale),
    }
}

/// Format a report group's category label: its bucketed key in the engine's compact date style for
/// the group's **own** decoded period, so a monthly group reads "1/2024" and a daily or semi-monthly
/// one "1/1/2024". A discrete (unbucketed) group and every non-temporal key format through the
/// locale default.
pub(crate) fn group_category_label(g: &GroupInstance, locale: &Locale) -> String {
    format_period_label(&g.key, locale, LabelPeriod::from_group(g.date_condition))
}

/// The engine's `GroupName` rendering of a date group's key at `period`: `M/YYYY` for a
/// month-granular period and `YYYY` for an annual one — dropping the day the period-start key still
/// carries. `None` for a day-granular or non-date period, whose group name is the full date the
/// field's own stored format and the locale already render.
pub(crate) fn group_name_period_text(key: &Value, period: LabelPeriod) -> Option<String> {
    let d = match key {
        Value::Date(d) => d,
        Value::DateTime(d, _) => d,
        _ => return None,
    };
    match period.date_style()? {
        DateLabelStyle::MonthDayYear => None,
        style => Some(style.render(d.year, d.month, d.day)),
    }
}

/// A temporal value as a civil day-number (the Gantt date axis's unit): a `Date` is its day count, a
/// `DateTime` adds the time-of-day as a day fraction. `None` for a non-temporal value, so a record
/// with no datable endpoint is skipped.
fn value_to_days(v: &Value) -> Option<f64> {
    match v {
        Value::Date(d) => Some(d.to_days() as f64),
        Value::DateTime(d, t) => Some(d.to_days() as f64 + t.to_seconds() as f64 / 86_400.0),
        _ => None,
    }
}

/// Parse a chart value binding's leading operation — either `"<Op> of …"` (`"Sum of id"`,
/// `"Count of {t.f}"`, `"Distinct Count of …"`) or a RAS summary function call (`"Sum ({t.f}, …)"`,
/// `"DistinctCount ({t.id}, …)"`) — into a [`SummaryOperation`]. `None` when it carries no
/// recognized operation prefix.
pub(crate) fn chart_summary_op(binding: &str) -> Option<SummaryOperation> {
    let trimmed = binding.trim();
    let op = if let Some((op, _)) = trimmed.split_once(" of ") {
        op
    } else if let Some((op, _)) = trimmed.split_once('(') {
        let op = op.trim();
        if op.starts_with('{') {
            return None;
        }
        op
    } else {
        return None;
    };
    Some(match op.trim().to_ascii_lowercase().as_str() {
        "sum" => SummaryOperation::Sum,
        "count" => SummaryOperation::Count,
        "distinct count" | "distinctcount" => SummaryOperation::DistinctCount,
        "average" | "avg" => SummaryOperation::Average,
        "maximum" | "max" => SummaryOperation::Maximum,
        "minimum" | "min" => SummaryOperation::Minimum,
        "median" => SummaryOperation::Median,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_data::{Dataset, FormulaRegistry, Row};
    use rpt_format_value::{Date, Locale};

    /// Every [`LabelPeriod`] maps to an explicit date-label style, each read off the engine's own
    /// output for that period: the four day-granular periods print `M/d/YYYY`, the three
    /// month-granular ones `M/YYYY`, and an annual bucket the bare year.
    #[test]
    fn period_label_styles_are_exhaustive_and_intentional() {
        use rpt_model::GroupCondition as G;
        let locale = Locale::default();
        // A mid-month day so the day-granular styles differ visibly from the month-granular ones.
        let d = Value::Date(Date::new(2024, 3, 7));
        let label = |p: LabelPeriod| format_period_label(&d, &locale, p);

        assert_eq!(label(LabelPeriod::Daily), "3/7/2024");
        assert_eq!(label(LabelPeriod::Weekly), "3/7/2024");
        assert_eq!(label(LabelPeriod::Biweekly), "3/7/2024");
        assert_eq!(label(LabelPeriod::Semimonthly), "3/7/2024");
        assert_eq!(label(LabelPeriod::Monthly), "3/2024");
        assert_eq!(label(LabelPeriod::Quarterly), "3/2024");
        assert_eq!(label(LabelPeriod::SemiAnnually), "3/2024");
        assert_eq!(label(LabelPeriod::Annually), "2024");
        // Biweekly is bucketed on fortnight-aligned two-week boundaries, not weekly ones.
        assert_eq!(LabelPeriod::Biweekly.group_condition(), Some(G::BiWeekly));

        // A non-date period (e.g. a boolean cross-tab dimension) falls back to the locale default,
        // never a date style.
        assert!(LabelPeriod::from_group(Some(G::EveryYes))
            .date_style()
            .is_none());
        assert_eq!(LabelPeriod::from_group(None), LabelPeriod::NonDate);

        // SDK ordinal 0 (None) is Crystal's daily/raw-value sentinel; Monthly is explicit ordinal 4.
        assert_eq!(LabelPeriod::from_chart(None), LabelPeriod::Daily);
        assert_eq!(
            LabelPeriod::from_chart(Some(rpt_model::ChartCategoryPeriod::Annually)),
            LabelPeriod::Annually
        );
    }

    /// A report group's category label is keyed off the group's **own** decoded period, never
    /// inferred from the key. The case that decides it: a period-start key that lands on the 1st of
    /// a month. A daily or semi-monthly group whose bucket is the 1st still prints the full
    /// `M/d/YYYY` (the engine's own rendering), where reading month-granularity off `day == 1` would
    /// mislabel it `M/YYYY`; an annual group's 1-January key prints the bare year, not `1/2024`.
    #[test]
    fn group_category_label_reads_the_period_not_the_key() {
        use rpt_model::GroupCondition as G;
        let locale = Locale::default();
        let first_of_month = Value::Date(Date::new(2024, 1, 1));
        let label = |cond: Option<G>, key: &Value| {
            group_category_label(
                &GroupInstance {
                    level: 0,
                    condition_field: "t.at".to_string(),
                    key: key.clone(),
                    date_condition: cond,
                    summaries: Vec::new(),
                    subgroups: Vec::new(),
                    details: Vec::new(),
                    hierarchy_children: Vec::new(),
                },
                &locale,
            )
        };

        // Day-granular periods keep the day even when the bucket is the 1st.
        assert_eq!(label(Some(G::Daily), &first_of_month), "1/1/2024");
        assert_eq!(label(Some(G::SemiMonthly), &first_of_month), "1/1/2024");
        assert_eq!(label(Some(G::Weekly), &first_of_month), "1/1/2024");
        assert_eq!(label(Some(G::BiWeekly), &first_of_month), "1/1/2024");
        // Month-granular periods drop it.
        assert_eq!(label(Some(G::Monthly), &first_of_month), "1/2024");
        assert_eq!(label(Some(G::Quarterly), &first_of_month), "1/2024");
        assert_eq!(label(Some(G::SemiAnnually), &first_of_month), "1/2024");
        // An annual bucket is the bare year.
        assert_eq!(label(Some(G::Annually), &first_of_month), "2024");

        // A weekly bucket that is not the 1st is unaffected either way.
        let mid = Value::Date(Date::new(2024, 3, 7));
        assert_eq!(label(Some(G::Weekly), &mid), "3/7/2024");
        // A discrete (unbucketed) group and a non-date key format through the locale default.
        assert_eq!(label(None, &first_of_month), "1/1/2024");
        assert_eq!(label(Some(G::Monthly), &Value::Str("East".into())), "East");
    }

    /// Build a flat (ungrouped) dataset from `(cat, "YYYY-MM-DD", amount)` triples.
    fn dataset(rows: &[(&str, (i32, u8, u8), f64)]) -> Dataset {
        let details: Vec<Row> = rows
            .iter()
            .map(|(cat, (y, m, d), amt)| {
                let mut r = Row::default();
                r.insert("cat", Value::Str((*cat).to_string()));
                r.insert("t.d", Value::Date(Date::new(*y, *m, *d)));
                r.insert("amt", Value::Number(*amt));
                r
            })
            .collect();
        Dataset {
            columns: Vec::new(),
            row_count: details.len(),
            groups: Vec::new(),
            details,
            grand_total: Vec::new(),
            params: Default::default(),
        }
    }

    fn dim(field: &str, period: Option<m::GroupCondition>) -> m::CrossTabDimension {
        m::CrossTabDimension {
            field_ref: field.to_string(),
            period,
            ..Default::default()
        }
    }

    /// A monthly-period date column dimension buckets the raw dates into one column per calendar
    /// month (ascending, labelled `M/YYYY`) rather than one per distinct date, and the cells /
    /// totals re-aggregate over the buckets. An empty intersection reads as the formatted zero.
    #[test]
    fn crosstab_pivot_buckets_date_column_by_month() {
        // Dates span two months, fed out of order; category B has no February row.
        let ds = dataset(&[
            ("A", (2024, 2, 5), 100.0),
            ("A", (2024, 1, 10), 5.0),
            ("A", (2024, 1, 20), 15.0),
            ("B", (2024, 1, 15), 50.0),
        ]);
        let measure = m::CrossTabMeasure {
            operation: m::SummaryOperation::Sum,
            field: "amt".to_string(),
            is_percentage: false,
        };
        let grid = crosstab_pivot(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &dim("cat", None),
            &dim("t.d", Some(m::GroupCondition::Monthly)),
            &[measure],
            None,
        );
        // Two monthly columns, ascending, labelled M/YYYY (not one column per distinct date).
        assert_eq!(grid.col_headers, vec!["1/2024", "2/2024"]);
        assert_eq!(grid.row_headers, vec!["A", "B"]);
        // A: Jan 5+15=20, Feb 100. B: Jan 50, Feb empty → 0.00.
        assert_eq!(grid.cells[0], vec!["20.00", "100.00"]);
        assert_eq!(grid.cells[1], vec!["50.00", "0.00"]);
        assert_eq!(grid.row_totals, vec!["120.00", "50.00"]);
        assert_eq!(grid.col_totals, vec!["70.00", "100.00"]);
        assert_eq!(grid.grand_total, "170.00");
    }

    /// Without a decoded period, a date column dimension keys on the raw value, one column per
    /// distinct date. The guard: four distinct dates yield four columns, versus two when bucketed
    /// monthly (the test above).
    #[test]
    fn crosstab_pivot_no_period_keeps_raw_date_columns() {
        let ds = dataset(&[
            ("A", (2024, 2, 5), 100.0),
            ("A", (2024, 1, 10), 5.0),
            ("A", (2024, 1, 20), 15.0),
            ("B", (2024, 1, 15), 50.0),
        ]);
        let measure = m::CrossTabMeasure {
            operation: m::SummaryOperation::Sum,
            field: "amt".to_string(),
            is_percentage: false,
        };
        let grid = crosstab_pivot(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &dim("cat", None),
            &dim("t.d", None),
            &[measure],
            None,
        );
        assert_eq!(grid.col_headers.len(), 4, "raw dates are not bucketed");
    }

    /// A cross-tab with two measures stacks both formatted values (`\n`-joined) in every cell and
    /// total, each with its operation's natural format: `Sum` grouped-2dp, `DistinctCount` a whole
    /// number.
    #[test]
    fn crosstab_pivot_stacks_multiple_measures() {
        // Two categories × one column; ids 1,2 in A (2 distinct), id 3 twice in B (1 distinct).
        let details: Vec<Row> = [
            ("A", 1.0, 10.0),
            ("A", 2.0, 20.0),
            ("B", 3.0, 5.0),
            ("B", 3.0, 15.0),
        ]
        .iter()
        .map(|(cat, id, amt)| {
            let mut r = Row::default();
            r.insert("cat", Value::Str((*cat).to_string()));
            r.insert("col", Value::Str("X".to_string()));
            r.insert("id", Value::Number(*id));
            r.insert("amt", Value::Number(*amt));
            r
        })
        .collect();
        let ds = Dataset {
            columns: Vec::new(),
            row_count: details.len(),
            groups: Vec::new(),
            details,
            grand_total: Vec::new(),
            params: Default::default(),
        };
        let measures = [
            m::CrossTabMeasure {
                operation: m::SummaryOperation::Sum,
                field: "amt".to_string(),
                is_percentage: false,
            },
            m::CrossTabMeasure {
                operation: m::SummaryOperation::DistinctCount,
                field: "id".to_string(),
                is_percentage: false,
            },
        ];
        let grid = crosstab_pivot(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &dim("cat", None),
            &dim("col", None),
            &measures,
            None,
        );
        // Each cell stacks Sum (2dp) over DistinctCount (whole number).
        assert_eq!(grid.cells[0], vec!["30.00\n2"], "A: sum 30, 2 distinct ids");
        assert_eq!(grid.cells[1], vec!["20.00\n1"], "B: sum 20, 1 distinct id");
        // Grand total re-aggregates the raw rows: sum 50, 3 distinct ids (1,2,3).
        assert_eq!(grid.grand_total, "50.00\n3");
    }

    #[test]
    fn crosstab_pivot_multilevel_nested_rows_and_cols_with_subtotals() {
        let details: Vec<Row> = [
            ("East", "Boston", "2024", "Q1", 10.0, 1.0),
            ("East", "Boston", "2024", "Q2", 20.0, 2.0),
            ("East", "New York", "2024", "Q1", 30.0, 1.0),
            ("West", "Seattle", "2025", "Q1", 40.0, 3.0),
        ]
        .iter()
        .map(|(reg, city, yr, q, amt, id)| {
            let mut r = Row::default();
            r.insert("reg", Value::Str((*reg).to_string()));
            r.insert("city", Value::Str((*city).to_string()));
            r.insert("yr", Value::Str((*yr).to_string()));
            r.insert("q", Value::Str((*q).to_string()));
            r.insert("amt", Value::Number(*amt));
            r.insert("id", Value::Number(*id));
            r
        })
        .collect();
        let ds = Dataset {
            columns: Vec::new(),
            row_count: details.len(),
            groups: Vec::new(),
            details,
            grand_total: Vec::new(),
            params: Default::default(),
        };
        let r0 = dim("reg", None);
        let r1 = dim("city", None);
        let c0 = dim("yr", None);
        let c1 = dim("q", None);
        let measures = [
            m::CrossTabMeasure {
                operation: m::SummaryOperation::Sum,
                field: "amt".to_string(),
                is_percentage: false,
            },
            m::CrossTabMeasure {
                operation: m::SummaryOperation::DistinctCount,
                field: "id".to_string(),
                is_percentage: false,
            },
        ];
        let grid = crosstab_pivot_multilevel(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &[&r0, &r1],
            &[&c0, &c1],
            &measures,
            &[],
            None,
        );
        assert_eq!(grid.row_levels, 2);
        assert_eq!(grid.col_levels, 2);
        // Rows: Boston, New York, East Total, Seattle, West Total (5 slots).
        assert_eq!(
            grid.row_headers,
            vec!["Boston", "New York", "East Total", "Seattle", "West Total"]
        );
        assert!(!grid.is_row_subtotal(0));
        assert!(grid.is_row_subtotal(2));
        assert!(grid.is_row_subtotal(4));
        // Cols: Q1(2024), Q2(2024), 2024 Total, Q1(2025), 2025 Total (5 slots).
        assert_eq!(
            grid.col_headers,
            vec!["Q1", "Q2", "2024 Total", "Q1", "2025 Total"]
        );
        // East subtotal × 2024 subtotal: Boston(10, id=1; 20, id=2) + NY(30, id=1) => Sum=60, DistinctCount=2!
        assert_eq!(grid.cells[2][2], "60.00\n2");
        assert_eq!(grid.row_totals[2], "60.00\n2");
        assert_eq!(grid.col_totals[2], "60.00\n2");
        assert_eq!(grid.grand_total, "100.00\n3");
    }

    #[test]
    fn crosstab_pivot_multilevel_honors_suppress_subtotal_and_suppress_label() {
        let details: Vec<Row> = [
            ("East", "Boston", "Q1", 10.0),
            ("East", "New York", "Q1", 20.0),
        ]
        .iter()
        .map(|(reg, city, q, amt)| {
            let mut r = Row::default();
            r.insert("reg", Value::Str((*reg).to_string()));
            r.insert("city", Value::Str((*city).to_string()));
            r.insert("q", Value::Str((*q).to_string()));
            r.insert("amt", Value::Number(*amt));
            r
        })
        .collect();
        let ds = Dataset {
            columns: Vec::new(),
            row_count: details.len(),
            groups: Vec::new(),
            details,
            grand_total: Vec::new(),
            params: Default::default(),
        };
        let mut r0 = dim("reg", None);
        r0.suppress_subtotal = true;
        r0.suppress_label = true;
        let r1 = dim("city", None);
        let c0 = dim("q", None);
        let measures = [m::CrossTabMeasure {
            operation: m::SummaryOperation::Sum,
            field: "amt".to_string(),
            is_percentage: false,
        }];
        let grid = crosstab_pivot_multilevel(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &[&r0, &r1],
            &[&c0],
            &measures,
            &[],
            None,
        );
        // No "East Total" row emitted because suppress_subtotal = true.
        assert_eq!(grid.row_headers, vec!["Boston", "New York"]);
        // Outer label suppressed to "".
        assert_eq!(grid.row_slots[0].labels, vec!["", "Boston"]);
        assert_eq!(grid.row_slots[1].labels, vec!["", "New York"]);
    }

    #[test]
    fn crosstab_pivot_percentage_of_sum_measure() {
        let details: Vec<Row> = [
            ("East", "Q1", 25.0),
            ("East", "Q2", 25.0),
            ("West", "Q1", 50.0),
        ]
        .iter()
        .map(|(reg, q, amt)| {
            let mut r = Row::default();
            r.insert("reg", Value::Str((*reg).to_string()));
            r.insert("q", Value::Str((*q).to_string()));
            r.insert("amt", Value::Number(*amt));
            r
        })
        .collect();
        let ds = Dataset {
            columns: Vec::new(),
            row_count: details.len(),
            groups: Vec::new(),
            details,
            grand_total: Vec::new(),
            params: Default::default(),
        };
        let r0 = dim("reg", None);
        let c0 = dim("q", None);
        let measures = [
            m::CrossTabMeasure {
                operation: m::SummaryOperation::Sum,
                field: "amt".to_string(),
                is_percentage: false,
            },
            m::CrossTabMeasure {
                operation: m::SummaryOperation::Sum,
                field: "amt".to_string(),
                is_percentage: true,
            },
        ];
        let grid = crosstab_pivot_multilevel(
            &ds,
            &FormulaRegistry::new(),
            &Locale::default(),
            &[&r0],
            &[&c0],
            &measures,
            &[],
            None,
        );
        assert_eq!(grid.cells[0], vec!["25.00\n25.00%", "25.00\n25.00%"]);
        assert_eq!(grid.cells[1], vec!["50.00\n50.00%", "0.00\n0.00%"]);
        assert_eq!(grid.row_totals, vec!["50.00\n50.00%", "50.00\n50.00%"]);
        assert_eq!(grid.col_totals, vec!["75.00\n75.00%", "25.00\n25.00%"]);
        assert_eq!(grid.grand_total, "100.00\n100.00%");
    }

    #[test]
    fn chart_summary_op_parses_of_and_function_call_bindings() {
        assert_eq!(chart_summary_op("Sum of id"), Some(SummaryOperation::Sum));
        assert_eq!(
            chart_summary_op("Sum ({orders.subtotal}, {orders.created_at}, \"daily\")"),
            Some(SummaryOperation::Sum)
        );
        assert_eq!(
            chart_summary_op("Average ({t.v}, {t.g})"),
            Some(SummaryOperation::Average)
        );
        assert_eq!(
            chart_summary_op("DistinctCount ({t.id}, {t.g})"),
            Some(SummaryOperation::DistinctCount)
        );
        assert_eq!(
            chart_summary_op("Distinct Count of {t.id}"),
            Some(SummaryOperation::DistinctCount)
        );
        assert_eq!(chart_summary_op("orders.subtotal"), None);
        assert_eq!(chart_summary_op("{orders.subtotal}"), None);
    }

    #[test]
    fn chart_series_multi_grouped_aggregates_bare_data_refs_from_definition_op_or_sum() {
        let mut r1 = Row::default();
        r1.insert("orders.subtotal", Value::Number(10.0));
        r1.insert("orders.tax_amount", Value::Number(2.0));
        let mut r2 = Row::default();
        r2.insert("orders.subtotal", Value::Number(30.0));
        r2.insert("orders.tax_amount", Value::Number(6.0));
        let mut r3 = Row::default();
        r3.insert("orders.subtotal", Value::Number(50.0));
        r3.insert("orders.tax_amount", Value::Number(5.0));

        let g1 = GroupInstance {
            level: 0,
            condition_field: "orders.created_at".into(),
            key: Value::Date(Date::new(2024, 1, 1)),
            date_condition: Some(m::GroupCondition::Monthly),
            summaries: Vec::new(),
            subgroups: Vec::new(),
            details: vec![r1, r2],
            hierarchy_children: Vec::new(),
        };
        let g2 = GroupInstance {
            level: 0,
            condition_field: "orders.created_at".into(),
            key: Value::Date(Date::new(2024, 2, 1)),
            date_condition: Some(m::GroupCondition::Monthly),
            summaries: Vec::new(),
            subgroups: Vec::new(),
            details: vec![r3],
            hierarchy_children: Vec::new(),
        };
        let ds = Dataset {
            columns: Vec::new(),
            row_count: 3,
            groups: vec![g1, g2],
            details: Vec::new(),
            grand_total: Vec::new(),
            params: Default::default(),
        };

        let mut chart = m::ChartObject {
            data_refs: vec!["orders.subtotal".into(), "orders.tax_amount".into()],
            ..Default::default()
        };
        chart.definition.data_refs = vec![
            "Sum ({orders.subtotal}, {orders.created_at}, \"daily\")".into(),
            "Average ({orders.tax_amount}, {orders.created_at}, \"daily\")".into(),
        ];

        let (cats, series) = chart_series_multi(&ds, &Locale::default(), &chart);
        assert_eq!(cats, vec!["1/2024", "2/2024"]);
        assert_eq!(series[0], ("orders.subtotal".into(), vec![40.0, 50.0]));
        assert_eq!(series[1], ("orders.tax_amount".into(), vec![4.0, 5.0]));
    }

    #[test]
    fn inner_field_and_second_group_fallback_resolve_definition_refs() {
        assert_eq!(
            inner_field("Sum ({shipment_charge.amount}, {charge_type.name})"),
            "shipment_charge.amount"
        );
        assert_eq!(inner_field("Sum of {t.v}"), "t.v");
        assert_eq!(inner_field("t.v"), "t.v");

        let mut r1 = Row::default();
        r1.insert("shipment.booked_date", Value::Date(Date::new(2024, 1, 5)));
        r1.insert("charge_type.name", Value::Str("Fuel Surcharge".into()));
        r1.insert("shipment_charge.amount", Value::Number(20.0));
        let mut r2 = Row::default();
        r2.insert("shipment.booked_date", Value::Date(Date::new(2024, 1, 18)));
        r2.insert("charge_type.name", Value::Str("Customs".into()));
        r2.insert("shipment_charge.amount", Value::Number(15.0));
        let mut r3 = Row::default();
        r3.insert("shipment.booked_date", Value::Date(Date::new(2024, 2, 2)));
        r3.insert("charge_type.name", Value::Str("Customs".into()));
        r3.insert("shipment_charge.amount", Value::Number(30.0));

        let g1 = GroupInstance {
            level: 0,
            condition_field: "shipment.booked_date".into(),
            key: Value::Date(Date::new(2024, 1, 1)),
            date_condition: Some(m::GroupCondition::Monthly),
            summaries: Vec::new(),
            subgroups: Vec::new(),
            details: vec![r1, r2],
            hierarchy_children: Vec::new(),
        };
        let g2 = GroupInstance {
            level: 0,
            condition_field: "shipment.booked_date".into(),
            key: Value::Date(Date::new(2024, 2, 1)),
            date_condition: Some(m::GroupCondition::Monthly),
            summaries: Vec::new(),
            subgroups: Vec::new(),
            details: vec![r3],
            hierarchy_children: Vec::new(),
        };
        let ds = Dataset {
            columns: Vec::new(),
            row_count: 3,
            groups: vec![g1, g2],
            details: Vec::new(),
            grand_total: Vec::new(),
            params: Default::default(),
        };

        let mut chart = m::ChartObject::default();
        chart.definition.category_refs =
            vec!["{shipment.booked_date}".into(), "{charge_type.name}".into()];
        chart.definition.data_refs =
            vec!["Sum ({shipment_charge.amount}, {charge_type.name})".into()];

        let (cats, series) = chart_series_multi(&ds, &Locale::default(), &chart);
        assert_eq!(cats, vec!["1/2024", "2/2024"]);
        assert_eq!(series[0], ("Customs".into(), vec![15.0, 30.0]));
        assert_eq!(series[1], ("Fuel Surcharge".into(), vec![20.0, 0.0]));
    }
}

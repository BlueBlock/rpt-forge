//! Line chart: a connecting polyline through the per-category points with a marker at each,
//! over the shared Num+Ord axis frame.

use super::common::{
    category_label, chart_frame, fmt_val, value_frac, value_label, ChartCtx, LABEL, PALETTE,
};
use rpt_model::{ChartArrangement, Rect, Twips};
use rpt_pages::{DrawOp, LineOp, Point, RectOp, Stroke};

/// Build the draw-ops for a line chart of `series` (category label → value): the shared axis frame
/// plus a connecting polyline through the per-category points with a marker at each. Drawn with
/// the existing `Line`/`Rect` ops — no new Page-IR primitive needed. `show_labels` gates the
/// per-point data-value labels (the report's decoded "show value" flag). Returns an empty vec if
/// `series` is empty.
pub(crate) fn line_chart(cx: &ChartCtx, series: &[(String, f64)]) -> Vec<DrawOp> {
    if series.is_empty() {
        return Vec::new();
    }
    let &ChartCtx {
        style,
        rect,
        title,
        axis_titles,
        show_labels,
        ..
    } = cx;
    let src = || cx.src();
    let mut ops: Vec<DrawOp> = Vec::new();
    let f = chart_frame(style, &mut ops, rect, title, axis_titles, series, &src);

    // Point per category, centered in its slot; y scales from the baseline like a bar's top.
    let point = |i: i32, val: f64| Point {
        x: Twips(f.plot_left + i * f.slot + f.slot / 2),
        y: Twips(f.plot_bottom - (value_frac(val, f.max_val) * f.plot_h as f64) as i32),
    };
    let line_stroke = Stroke {
        color: PALETTE[0],
        width: Twips(30),
        style: rpt_pages::LineStyle::Single,
    };
    // Connecting polyline: one segment between consecutive points.
    for i in 1..series.len() as i32 {
        ops.push(DrawOp::Line(LineOp {
            from: point(i - 1, series[(i - 1) as usize].1),
            to: point(i, series[i as usize].1),
            stroke: line_stroke,
            source: src(),
        }));
    }
    // Marker (small filled square) + (thinned) category label at each point.
    const M: i32 = 90; // marker half-extent (~0.06")
    let stride = f.cats.stride;
    for (i, (label, val)) in series.iter().enumerate() {
        let i = i as i32;
        let p = point(i, *val);
        ops.push(DrawOp::Rect(RectOp {
            bounds: Rect {
                left: Twips(p.x.0 - M),
                top: Twips(p.y.0 - M),
                width: Twips(M * 2),
                height: Twips(M * 2),
            },
            fill: Some(PALETTE[0].into()),
            stroke: None,
            corner_radius: Twips(0),
            source: src(),
        }));
        // Value label above each marker, gated on "show value".
        if show_labels {
            ops.push(value_label(
                style,
                p.x.0,
                (p.y.0 - M - 230).max(f.plot_top()),
                &fmt_val(*val),
                LABEL,
                &src,
            ));
        }
        if (i as usize).is_multiple_of(stride) {
            ops.push(category_label(style, &f, i, label, &src));
        }
    }

    ops
}

/// Build the draw-ops for a multi-series line chart: `categories` are the X-axis category labels,
/// `series_names` name each data series (for the caller's legend), and `values[cat][series]` is the
/// value of each series in each category. Each series is drawn as its own connecting polyline with
/// a marker at each point, colored by its index in the shared palette (so the legend the caller
/// composes from `series_names` matches). `arrangement` selects how the series share the value axis:
///
/// - [`Clustered`](ChartArrangement::Clustered): every series is plotted independently over the same
///   baseline, so its line traces the raw per-category value (the natural multi-line chart).
/// - [`Stacked`](ChartArrangement::Stacked): each series' line traces the running sum of the series
///   up to it, with the value axis spanning `0..max(Σ series)`.
/// - [`Percent`](ChartArrangement::Percent): stacked after normalizing each category to its own sum,
///   so every category's topmost line reaches 100%.
///
/// `show_labels` gates the per-point data-value labels (the raw value, not the running total). Returns
/// an empty vec if there are no categories or no series.
pub(crate) fn line_chart_multi(
    cx: &ChartCtx,
    categories: &[String],
    series_names: &[String],
    values: &[Vec<f64>],
    arrangement: ChartArrangement,
) -> Vec<DrawOp> {
    let n_series = series_names.len();
    if categories.is_empty() || n_series == 0 {
        return Vec::new();
    }
    let &ChartCtx {
        style,
        rect,
        title,
        axis_titles,
        show_labels,
        ..
    } = cx;
    let src = || cx.src();
    let mut ops: Vec<DrawOp> = Vec::new();

    // The value-axis scale depends on the arrangement: the tallest single point (clustered), the
    // tallest stacked total (stacked), or a fixed 0..100 (percent). Build one representative value per
    // category so the shared frame reserves `categories.len()` slots and scales to the right maximum.
    let frame_series: Vec<(String, f64)> = categories
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let v = match arrangement {
                ChartArrangement::Clustered => {
                    values[ci].iter().copied().fold(0.0_f64, |m, v| m.max(v))
                }
                ChartArrangement::Stacked => values[ci].iter().map(|v| v.max(0.0)).sum(),
                ChartArrangement::Percent => 100.0,
            };
            (c.clone(), v)
        })
        .collect();
    let f = chart_frame(
        style,
        &mut ops,
        rect,
        title,
        axis_titles,
        &frame_series,
        &src,
    );

    // The value (in axis units) each series' point sits at, given the arrangement: raw for clustered,
    // the running sum of the series up to it for stacked, the cumulative percentage for percent. A
    // missing row/column entry reads as 0.0 so a ragged `values` never panics.
    let top_value = |ci: usize, s: usize| -> f64 {
        match arrangement {
            ChartArrangement::Clustered => values[ci].get(s).copied().unwrap_or(0.0),
            ChartArrangement::Stacked => values[ci].iter().take(s + 1).map(|v| v.max(0.0)).sum(),
            ChartArrangement::Percent => {
                let total: f64 = values[ci].iter().map(|v| v.max(0.0)).sum();
                if total > 0.0 {
                    values[ci]
                        .iter()
                        .take(s + 1)
                        .map(|v| v.max(0.0) / total * 100.0)
                        .sum()
                } else {
                    0.0
                }
            }
        }
    };

    let stride = f.cats.stride;
    // One polyline per series: a segment between consecutive categories, then the markers (and, gated
    // on "show value", value labels) at each point. The point's x is centred in the category slot.
    const M: i32 = 90; // marker half-extent (~0.06")
    let x_of = |ci: usize| Twips(f.plot_left + ci as i32 * f.slot + f.slot / 2);
    let y_of = |ci: usize, s: usize| {
        Twips(f.plot_bottom - (value_frac(top_value(ci, s), f.max_val) * f.plot_h as f64) as i32)
    };

    for s in 0..n_series {
        let color = PALETTE[s % PALETTE.len()];
        let line_stroke = Stroke {
            color,
            width: Twips(30),
            style: rpt_pages::LineStyle::Single,
        };
        // Connecting polyline through this series' per-category points.
        for ci in 1..categories.len() {
            ops.push(DrawOp::Line(LineOp {
                from: Point {
                    x: x_of(ci - 1),
                    y: y_of(ci - 1, s),
                },
                to: Point {
                    x: x_of(ci),
                    y: y_of(ci, s),
                },
                stroke: line_stroke,
                source: src(),
            }));
        }
        // Marker (small filled square) + (thinned) value label at each point.
        for (ci, row) in values.iter().enumerate().take(categories.len()) {
            let x = x_of(ci).0;
            let y = y_of(ci, s).0;
            ops.push(DrawOp::Rect(RectOp {
                bounds: Rect {
                    left: Twips(x - M),
                    top: Twips(y - M),
                    width: Twips(M * 2),
                    height: Twips(M * 2),
                },
                fill: Some(color.into()),
                stroke: None,
                corner_radius: Twips(0),
                source: src(),
            }));
            if show_labels {
                let raw = row.get(s).copied().unwrap_or(0.0);
                ops.push(value_label(
                    style,
                    x,
                    (y - M - 230).max(f.plot_top()),
                    &fmt_val(raw),
                    LABEL,
                    &src,
                ));
            }
        }
    }

    // Category labels are drawn once per category (thinned by stride), independent of the series count.
    for (ci, cat) in categories.iter().enumerate() {
        if ci.is_multiple_of(stride) {
            ops.push(category_label(style, &f, ci as i32, cat, &src));
        }
    }

    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::common::AxisTitles;

    fn rect() -> Rect {
        Rect {
            left: Twips(100),
            top: Twips(100),
            width: Twips(8000),
            height: Twips(5000),
        }
    }

    /// The marker rectangles in emit order (the frame emits axes/gridlines as lines and labels as
    /// text, so every `Rect` op is a marker). Order is series-major, category-minor.
    fn markers(ops: &[DrawOp]) -> Vec<(i32, i32)> {
        ops.iter()
            .filter_map(|o| match o {
                DrawOp::Rect(r) => Some((r.bounds.left.0, r.bounds.top.0)),
                _ => None,
            })
            .collect()
    }

    fn line_count(ops: &[DrawOp]) -> usize {
        ops.iter().filter(|o| matches!(o, DrawOp::Line(_))).count()
    }

    #[test]
    fn multi_empty_yields_no_ops() {
        assert!(line_chart_multi(
            &ChartCtx::test(rect(), "T", AxisTitles::default(), false),
            &[],
            &["A".to_string()],
            &[],
            ChartArrangement::Clustered,
        )
        .is_empty());
        assert!(line_chart_multi(
            &ChartCtx::test(rect(), "T", AxisTitles::default(), false),
            &["Q1".to_string()],
            &[],
            &[vec![]],
            ChartArrangement::Clustered,
        )
        .is_empty());
    }

    /// Clustered: `n_series · n_cat` markers (one per series per category) and one polyline per series
    /// connecting the categories (2 categories → 1 segment each → `n_series` segments beyond the axes).
    #[test]
    fn clustered_draws_one_polyline_per_series() {
        let categories = vec!["Q1".to_string(), "Q2".to_string()];
        let names = vec!["A".to_string(), "B".to_string()];
        let values = vec![vec![10.0, 20.0], vec![30.0, 5.0]];
        let ops = line_chart_multi(
            &ChartCtx::test(rect(), "T", AxisTitles::default(), false),
            &categories,
            &names,
            &values,
            ChartArrangement::Clustered,
        );
        assert_eq!(markers(&ops).len(), 4, "n_series·n_cat markers");
        // Two axes + gridlines exceed 2; each of the 2 series adds 1 segment (2 cats → 1 seg).
        assert!(line_count(&ops) >= 4, "axes + one segment per series");
    }

    /// Stacked: within a category the lines are cumulative, so a later series' marker sits at or above
    /// (≤ y) the earlier series' marker for the same category.
    #[test]
    fn stacked_lines_accumulate() {
        let categories = vec!["Q1".to_string(), "Q2".to_string()];
        let names = vec!["A".to_string(), "B".to_string()];
        let values = vec![vec![10.0, 20.0], vec![30.0, 5.0]];
        let ops = line_chart_multi(
            &ChartCtx::test(rect(), "T", AxisTitles::default(), false),
            &categories,
            &names,
            &values,
            ChartArrangement::Stacked,
        );
        let ms = markers(&ops);
        assert_eq!(ms.len(), 4, "n_series·n_cat markers");
        // Series-major order: B (series 1) is cumulative A+B → its marker is no lower than A's.
        for cat in 0..2 {
            let (_, y_a) = ms[cat];
            let (_, y_b) = ms[2 + cat];
            assert!(
                y_b <= y_a,
                "stacked B (cumulative) sits at/above A: y_a={y_a} y_b={y_b}"
            );
        }
    }

    /// Percent: every category is normalized to 100%, so the topmost series' marker for each category
    /// reaches the same height (the 100% line).
    #[test]
    fn percent_normalizes_top_to_full_height() {
        let categories = vec!["Q1".to_string(), "Q2".to_string()];
        let names = vec!["A".to_string(), "B".to_string()];
        // Totals differ (20 vs 120) but the topmost line must reach the same 100% height.
        let values = vec![vec![10.0, 10.0], vec![30.0, 90.0]];
        let ops = line_chart_multi(
            &ChartCtx::test(rect(), "T", AxisTitles::default(), false),
            &categories,
            &names,
            &values,
            ChartArrangement::Percent,
        );
        let ms = markers(&ops);
        assert_eq!(ms.len(), 4, "n_series·n_cat markers");
        // Topmost series (B) markers: y for Q1 (index 3) ≈ y for Q2 (index 5 → but only 4 markers),
        // so compare B's two markers (indices 2 and 3).
        let (_, y_b_q1) = ms[2];
        let (_, y_b_q2) = ms[3];
        assert!(
            (y_b_q1 - y_b_q2).abs() <= 2,
            "percent top lines reach the same height: {y_b_q1} vs {y_b_q2}"
        );
    }

    /// Extreme / misconfigured multi-series inputs must not panic and must keep every marker within a
    /// sane multiple of the chart rect (ragged `values`, NaN/Inf, an all-zero series).
    #[test]
    fn extreme_multi_inputs_do_not_panic() {
        let r = Rect {
            left: Twips(100),
            top: Twips(100),
            width: Twips(6000),
            height: Twips(4000),
        };
        let run = |values: &[Vec<f64>]| {
            let cats = vec!["x".to_string(); values.len().max(1)];
            let names = vec!["A".to_string(), "B".to_string()];
            let ops = line_chart_multi(
                &ChartCtx::test(r, "T", AxisTitles::default(), true),
                &cats,
                &names,
                values,
                ChartArrangement::Clustered,
            );
            for op in &ops {
                if let DrawOp::Rect(rc) = op {
                    assert!(rc.bounds.width.0.abs() < 10 * r.width.0, "bounded width");
                    assert!(rc.bounds.height.0.abs() < 10 * r.height.0, "bounded height");
                }
            }
        };
        // All-zero series.
        run(&[vec![0.0, 0.0], vec![0.0, 0.0]]);
        // Ragged rows (a shorter row must still draw without panicking).
        run(&[vec![5.0], vec![3.0, 7.0]]);
        // Non-finite values.
        run(&[vec![f64::NAN, f64::INFINITY], vec![3.0, 1e18]]);
    }
}

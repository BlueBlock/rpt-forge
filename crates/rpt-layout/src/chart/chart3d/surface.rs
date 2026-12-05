//! 3-D surface mesh chart: categories run along X (the shared Num+Ord frame slots) and data series
//! recede along Z, with each series drawn as a continuous **top ribbon** — a strip of quads joining
//! consecutive category heights across the series' z-band. Unlike the riser there are no front/side
//! faces and no directional shading: the native surface fills each series a flat palette color
//! rather than per-facet normal shading, and the ribbons are globally painter-sorted
//! back-to-front over the same scenery walls/floor.

use super::projection::{face, p3};
use super::scene::{compose, setup_3d};
#[cfg(test)]
use crate::chart::common::AxisTitles;
use crate::chart::common::{ChartCtx, PALETTE};
#[cfg(test)]
use rpt_model::Rect;
use rpt_pages::DrawOp;

/// Build the draw-ops for a 3-D surface chart. `categories` are the X-axis slots; `series` is one row
/// per data binding (`name`, value-per-category), receding along Z. Each series is a top ribbon of
/// `categories.len() − 1` flat quads (`PALETTE[s]`, no shading), so a chart of `S` series over `C`
/// categories has `S × (C − 1)` data faces. Draws the background room first, then the ribbon
/// quads globally painter-sorted back-to-front, then the category labels. Returns an empty vec if
/// there is nothing to plot or a single category (no segment to span).
pub(crate) fn surface_3d(
    cx: &ChartCtx,
    categories: &[String],
    series: &[(String, Vec<f64>)],
    view_angle: rpt_model::ChartViewAngle,
) -> Vec<DrawOp> {
    let (s_count, c_count) = (series.len(), categories.len());
    if s_count == 0 || c_count < 2 {
        return Vec::new();
    }
    let &ChartCtx {
        style,
        rect,
        title,
        axis_titles,
        ..
    } = cx;
    let src = || cx.src();

    // Frame, projection, and background scenery from the shared 3-D scene setup (single depth band).
    let (f, max_val, proj, background, axis_labels) = setup_3d(
        style,
        rect,
        title,
        axis_titles,
        categories,
        series,
        view_angle,
        &src,
    );

    let plot_left = f.plot_left;
    let plot_bottom = f.plot_bottom;

    // Category grid: a point per category, centred in its slot (as line/area), at the scaled height.
    let slot = f.slot;
    let x_at = |c: usize| (plot_left + c as i32 * slot + slot / 2) as f64;
    let y_at = |v: f64| (plot_bottom - ((v.max(0.0) / max_val) * f.plot_h as f64) as i32) as f64;

    // When two or more series are present, connect adjacent series (s → s+1) into a continuous
    // 3-D surface mesh (no inter-band gap, no black quad outlines), matching the native surface
    // chart. Series 0 sits at the far-left (z near 1.0) and series S-1 at the front-bottom (z near
    // 0.0), matching the series axis order. A single series falls back to a flat ribbon.
    let mut data_faces: Vec<(DrawOp, f64)> = Vec::new();
    if s_count >= 2 {
        let z_at = |s: usize| 1.0 - (s as f64 + 0.5) / s_count as f64;
        for s in 0..s_count - 1 {
            let z0 = z_at(s);
            let z1 = z_at(s + 1);
            let color = PALETTE[(s + 1) % PALETTE.len()];
            let vals0 = &series[s].1;
            let vals1 = &series[s + 1].1;
            for c in 0..c_count - 1 {
                let (x0, x1) = (x_at(c), x_at(c + 1));
                let y00 = y_at(vals0.get(c).copied().unwrap_or(0.0));
                let y01 = y_at(vals0.get(c + 1).copied().unwrap_or(0.0));
                let y10 = y_at(vals1.get(c).copied().unwrap_or(0.0));
                let y11 = y_at(vals1.get(c + 1).copied().unwrap_or(0.0));
                data_faces.push(face(
                    &proj,
                    &[
                        p3(x0, y00, z0),
                        p3(x1, y01, z0),
                        p3(x1, y11, z1),
                        p3(x0, y10, z1),
                    ],
                    color,
                    None,
                    &src,
                ));
            }
        }
    } else {
        let vals = &series[0].1;
        let color = PALETTE[0];
        for c in 0..c_count - 1 {
            let (v0, v1) = (
                vals.get(c).copied().unwrap_or(0.0),
                vals.get(c + 1).copied().unwrap_or(0.0),
            );
            let (x0, x1) = (x_at(c), x_at(c + 1));
            let (y0, y1) = (y_at(v0), y_at(v1));
            data_faces.push(face(
                &proj,
                &[
                    p3(x0, y0, 0.25),
                    p3(x1, y1, 0.25),
                    p3(x1, y1, 0.75),
                    p3(x0, y0, 0.75),
                ],
                color,
                None,
                &src,
            ));
        }
    }

    compose(background, data_faces, axis_labels)
}

#[cfg(test)]
mod tests {
    use super::super::scene::ROOM_FACES;
    use super::*;
    use rpt_pages::Fill;

    fn rect() -> Rect {
        Rect {
            left: rpt_model::Twips(100),
            top: rpt_model::Twips(100),
            width: rpt_model::Twips(6000),
            height: rpt_model::Twips(4000),
        }
    }

    fn fills(ops: &[DrawOp]) -> Vec<rpt_model::Color> {
        ops.iter()
            .filter_map(|o| match o {
                DrawOp::Polygon(p) => match &p.fill {
                    Some(Fill::Solid(c)) => Some(*c),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn empty_or_single_category_yields_no_ops() {
        let cats = vec!["A".to_string(), "B".to_string()];
        let series = vec![("s".to_string(), vec![1.0, 2.0])];
        let cx = ChartCtx::test(rect(), "T", AxisTitles::default(), false);
        assert!(surface_3d(&cx, &[], &series, rpt_model::ChartViewAngle::Standard).is_empty());
        assert!(surface_3d(&cx, &cats, &[], rpt_model::ChartViewAngle::Standard).is_empty());
        // A single category has no segment to span.
        let one = vec!["A".to_string()];
        let s1 = vec![("s".to_string(), vec![1.0])];
        assert!(surface_3d(&cx, &one, &s1, rpt_model::ChartViewAngle::Standard).is_empty());
    }

    #[test]
    fn face_count_is_planes_plus_s_minus_one_times_c_minus_one() {
        let cats: Vec<String> = (0..10).map(|c| format!("c{c}")).collect();
        let series = vec![
            ("s1".to_string(), (0..10).map(|c| c as f64 + 1.0).collect()),
            ("s2".to_string(), (0..10).map(|c| (10 - c) as f64).collect()),
            ("s3".to_string(), (0..10).map(|c| (c % 5) as f64).collect()),
        ];
        let ops = surface_3d(
            &ChartCtx::test(rect(), "Surf", AxisTitles::default(), false),
            &cats,
            &series,
            rpt_model::ChartViewAngle::Standard,
        );
        let polys = fills(&ops).len();
        // The room's faces + (S−1)×(C−1) continuous surface mesh quads.
        assert_eq!(
            polys,
            ROOM_FACES + 2 * 9,
            "room + (S−1)×(C−1) mesh quads, got {polys}"
        );
    }

    #[test]
    fn surface_mesh_quads_are_borderless_while_room_faces_keep_outlines() {
        use super::super::projection::FACE_INK;
        let cats: Vec<String> = (0..4).map(|c| format!("c{c}")).collect();
        let series = vec![
            ("s1".to_string(), vec![1.0, 5.0, 3.0, 7.0]),
            ("s2".to_string(), vec![2.0, 4.0, 6.0, 1.0]),
        ];
        let ops = surface_3d(
            &ChartCtx::test(rect(), "", AxisTitles::default(), false),
            &cats,
            &series,
            rpt_model::ChartViewAngle::Standard,
        );
        let polys: Vec<_> = ops
            .iter()
            .filter_map(|o| match o {
                DrawOp::Polygon(p) => Some(p),
                _ => None,
            })
            .collect();
        assert!(
            polys[..ROOM_FACES]
                .iter()
                .all(|p| p.stroke.as_ref().is_some_and(|s| s.color == FACE_INK)),
            "room faces carry the black outline"
        );
        assert!(
            polys[ROOM_FACES..].iter().all(|p| p.stroke.is_none()),
            "surface mesh quads are borderless"
        );
    }

    #[test]
    fn each_surface_band_uses_its_palette_color() {
        let cats: Vec<String> = (0..4).map(|c| format!("c{c}")).collect();
        let series = vec![
            ("s1".to_string(), vec![1.0, 5.0, 3.0, 7.0]),
            ("s2".to_string(), vec![2.0, 4.0, 6.0, 1.0]),
            ("s3".to_string(), vec![3.0, 2.0, 4.0, 5.0]),
        ];
        let ops = surface_3d(
            &ChartCtx::test(rect(), "", AxisTitles::default(), false),
            &cats,
            &series,
            rpt_model::ChartViewAngle::Standard,
        );
        let data = &fills(&ops)[ROOM_FACES..];
        assert_eq!(data.len(), 2 * 3, "(S−1)×(C−1) mesh quads");
        assert!(
            data.iter().all(|&c| c == PALETTE[1] || c == PALETTE[2]),
            "bands use PALETTE[1] and PALETTE[2]"
        );
        let n1 = data.iter().filter(|&&c| c == PALETTE[1]).count();
        let n2 = data.iter().filter(|&&c| c == PALETTE[2]).count();
        assert_eq!((n1, n2), (3, 3), "each band contributes C−1 quads");
    }
}

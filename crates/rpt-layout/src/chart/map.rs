//! Geographic choropleth map renderer for [`rpt_model::MapObject`].
//!
//! Renders a decoded Crystal `IMapObject` into pure Page-IR [`DrawOp`] primitives with zero
//! external geometry dependencies and full WASM portability:
//! - When at least half of the non-empty region keys match US states (2-letter postal codes or full
//!   state names), draws a geographic 11×8 US state tile-map choropleth.
//! - When at least half match Canadian provinces/territories, draws a 7×4 Canada tile-map
//!   choropleth.
//! - For any other geographic domain (world countries, custom sales territories, cities), draws a
//!   ranked horizontal regional choropleth grid sorted descending by value.

use super::common::{fmt_val, AXIS, LABEL, WHITE};
use rpt_model::{Color, Rect, Twips};
use rpt_pages::{DrawOp, FontSpec, ObjectKind, ObjectRef, RectOp, Stroke, TextAlign, TextRun};
use std::collections::HashMap;

/// Five-tier sequential blue choropleth ramp (light → deep) matching Crystal's classic thematic map
/// shading, plus a soft neutral fill for regions with no matching rows.
const RAMP: [Color; 5] = [
    Color {
        a: 255,
        r: 0xd6,
        g: 0xe6,
        b: 0xf4,
    },
    Color {
        a: 255,
        r: 0x9e,
        g: 0xc5,
        b: 0xe6,
    },
    Color {
        a: 255,
        r: 0x64,
        g: 0x9b,
        b: 0xcb,
    },
    Color {
        a: 255,
        r: 0x35,
        g: 0x6b,
        b: 0x9e,
    },
    Color {
        a: 255,
        r: 0x1b,
        g: 0x3e,
        b: 0x66,
    },
];

const NO_DATA_FILL: Color = Color {
    a: 255,
    r: 0xec,
    g: 0xef,
    b: 0xf3,
};

const TILE_BORDER: Color = Color {
    a: 255,
    r: 0xb8,
    g: 0xc4,
    b: 0xd0,
};

/// Geographic tile position: `(2-letter code, full name, grid col, grid row)`.
type TileSpec = (&'static str, &'static str, i32, i32);

/// Standard 11×8 geographic tile grid for the 50 US states + DC.
const US_TILES: &[TileSpec] = &[
    ("AK", "alaska", 0, 0),
    ("ME", "maine", 10, 0),
    ("VT", "vermont", 9, 1),
    ("NH", "new hampshire", 10, 1),
    ("WA", "washington", 1, 2),
    ("ID", "idaho", 2, 2),
    ("MT", "montana", 3, 2),
    ("ND", "north dakota", 4, 2),
    ("MN", "minnesota", 5, 2),
    ("WI", "wisconsin", 6, 2),
    ("MI", "michigan", 7, 2),
    ("NY", "new york", 8, 2),
    ("MA", "massachusetts", 9, 2),
    ("RI", "rhode island", 10, 2),
    ("OR", "oregon", 1, 3),
    ("NV", "nevada", 2, 3),
    ("WY", "wyoming", 3, 3),
    ("SD", "south dakota", 4, 3),
    ("IA", "iowa", 5, 3),
    ("IL", "illinois", 6, 3),
    ("IN", "indiana", 7, 3),
    ("OH", "ohio", 8, 3),
    ("PA", "pennsylvania", 9, 3),
    ("NJ", "new jersey", 10, 3),
    ("CT", "connecticut", 10, 4),
    ("CA", "california", 1, 4),
    ("UT", "utah", 2, 4),
    ("CO", "colorado", 3, 4),
    ("NE", "nebraska", 4, 4),
    ("MO", "missouri", 5, 4),
    ("KY", "kentucky", 6, 4),
    ("WV", "west virginia", 7, 4),
    ("VA", "virginia", 8, 4),
    ("MD", "maryland", 9, 4),
    ("DE", "delaware", 9, 5),
    ("DC", "district of columbia", 10, 5),
    ("AZ", "arizona", 2, 5),
    ("NM", "new mexico", 3, 5),
    ("KS", "kansas", 4, 5),
    ("AR", "arkansas", 5, 5),
    ("TN", "tennessee", 6, 5),
    ("NC", "north carolina", 7, 5),
    ("SC", "south carolina", 8, 5),
    ("OK", "oklahoma", 4, 6),
    ("LA", "louisiana", 5, 6),
    ("MS", "mississippi", 6, 6),
    ("AL", "alabama", 7, 6),
    ("GA", "georgia", 8, 6),
    ("HI", "hawaii", 0, 7),
    ("TX", "texas", 4, 7),
    ("FL", "florida", 8, 7),
];

/// Geographic 7×4 tile grid for the 13 Canadian provinces & territories.
const CA_TILES: &[TileSpec] = &[
    ("YT", "yukon", 0, 0),
    ("NT", "northwest territories", 1, 0),
    ("NU", "nunavut", 2, 0),
    ("BC", "british columbia", 0, 1),
    ("AB", "alberta", 1, 1),
    ("SK", "saskatchewan", 2, 1),
    ("MB", "manitoba", 3, 1),
    ("ON", "ontario", 4, 1),
    ("QC", "quebec", 5, 1),
    ("NL", "newfoundland and labrador", 6, 1),
    ("NB", "new brunswick", 5, 2),
    ("PE", "prince edward island", 6, 2),
    ("NS", "nova scotia", 6, 3),
];

/// Look up a region string against `tiles`, matching either its 2-letter code or full name
/// (case-insensitive, trimmed).
fn match_tile<'a>(raw: &str, tiles: &'a [TileSpec]) -> Option<&'a str> {
    let norm = raw.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return None;
    }
    tiles
        .iter()
        .find(|&&(code, full, _, _)| norm == full || norm.eq_ignore_ascii_case(code))
        .map(|&(code, _, _, _)| code)
}

/// Choose the choropleth tier `0..5` for `v` within `[lo, hi]`.
fn tier_index(v: f64, lo: f64, hi: f64) -> usize {
    if (hi - lo).abs() <= f64::EPSILON {
        return RAMP.len() - 1;
    }
    let frac = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    ((frac * RAMP.len() as f64).floor() as usize).min(RAMP.len() - 1)
}

/// Contrasting label ink for a tile filled with tier `t`.
fn tier_ink(t: usize) -> Color {
    if t >= 3 {
        WHITE
    } else {
        LABEL
    }
}

/// Build the draw-ops for a geographic choropleth map inside `rect`.
///
/// `data` carries `(region_label, aggregated_value)` pairs. Returns an empty vec when `data` is
/// empty so the caller can emit a clean diagnostic/placeholder.
pub(crate) fn map_chart(
    rect: Rect,
    title: &str,
    data: &[(String, f64)],
    section_name: &str,
    obj_name: &str,
) -> Vec<DrawOp> {
    if data.is_empty() {
        return Vec::new();
    }
    let src = || Some(ObjectRef::new(section_name, ObjectKind::Chart).named(obj_name));
    let mut ops: Vec<DrawOp> = Vec::new();
    let (rl, rt, rw, rh) = (rect.left.0, rect.top.0, rect.width.0, rect.height.0);
    let pad = 80;

    // Subtle map frame.
    ops.push(DrawOp::Rect(RectOp {
        bounds: rect,
        fill: Some(WHITE.into()),
        stroke: Some(Stroke {
            color: TILE_BORDER,
            width: Twips(10),
            style: rpt_pages::LineStyle::Single,
        }),
        corner_radius: Twips(0),
        source: src(),
    }));

    // Optional centered title band at top.
    let title_h = if title.is_empty() {
        0
    } else {
        (rh / 9).clamp(240, 400)
    };
    if !title.is_empty() {
        ops.push(DrawOp::Text(TextRun {
            bounds: Rect {
                left: Twips(rl + pad),
                top: Twips(rt + pad / 2),
                width: Twips((rw - 2 * pad).max(1)),
                height: Twips(title_h),
            },
            text: title.to_string(),
            font: FontSpec {
                family: "Arial".into(),
                size_pt: 11.0,
                bold: true,
                ..Default::default()
            },
            color: LABEL,
            align: TextAlign::Center,
            rotation: 0.0,
            metrics: None,
            character_spacing: Twips(0),
            source: src(),
        }));
    }

    let lo = data.iter().map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
    let hi = data
        .iter()
        .map(|(_, v)| *v)
        .fold(f64::NEG_INFINITY, f64::max);

    // Reserve a right-side legend strip when the map is wide enough.
    let legend_w = if rw >= 3600 {
        (rw / 4).clamp(1200, 2100)
    } else {
        0
    };
    let body_left = rl + pad;
    let body_top = rt + title_h + pad;
    let body_w = (rw - legend_w - 2 * pad).max(1);
    let body_h = (rh - title_h - 2 * pad).max(1);

    // Detect whether the dataset represents US states or Canadian provinces.
    let us_hits = data
        .iter()
        .filter(|(k, _)| match_tile(k, US_TILES).is_some())
        .count();
    let ca_hits = data
        .iter()
        .filter(|(k, _)| match_tile(k, CA_TILES).is_some())
        .count();

    let tile_spec = if us_hits * 2 >= data.len() && us_hits >= ca_hits {
        Some((US_TILES, 11, 8))
    } else if ca_hits * 2 >= data.len() {
        Some((CA_TILES, 7, 4))
    } else {
        None
    };

    if let Some((tiles, cols, rows)) = tile_spec {
        let mut by_code: HashMap<&str, f64> = HashMap::new();
        for (k, v) in data {
            if let Some(code) = match_tile(k, tiles) {
                *by_code.entry(code).or_insert(0.0) += *v;
            }
        }
        let tile_lo = by_code
            .values()
            .copied()
            .fold(f64::INFINITY, f64::min)
            .min(lo);
        let tile_hi = by_code
            .values()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            .max(hi);
        let gap = 25;
        let cell_w = ((body_w - gap * (cols - 1)) / cols).max(1);
        let cell_h = ((body_h - gap * (rows - 1)) / rows).max(1);
        let side = cell_w.min(cell_h).max(1);
        let grid_w = side * cols + gap * (cols - 1);
        let grid_h = side * rows + gap * (rows - 1);
        let ox = body_left + (body_w - grid_w) / 2;
        let oy = body_top + (body_h - grid_h) / 2;
        let label_pt = ((side as f32) / 55.0).clamp(5.5, 9.0);

        for &(code, _, col, row) in tiles {
            let tx = ox + col * (side + gap);
            let ty = oy + row * (side + gap);
            let (fill, ink) = match by_code.get(code).copied() {
                Some(v) => {
                    let t = tier_index(v, tile_lo, tile_hi);
                    (RAMP[t], tier_ink(t))
                }
                None => (NO_DATA_FILL, AXIS),
            };
            let tile_rect = Rect {
                left: Twips(tx),
                top: Twips(ty),
                width: Twips(side),
                height: Twips(side),
            };
            ops.push(DrawOp::Rect(RectOp {
                bounds: tile_rect,
                fill: Some(fill.into()),
                stroke: Some(Stroke {
                    color: TILE_BORDER,
                    width: Twips(10),
                    style: rpt_pages::LineStyle::Single,
                }),
                corner_radius: Twips(20),
                source: src(),
            }));
            let text_h = (side / 2).max(120);
            ops.push(DrawOp::Text(TextRun {
                bounds: Rect {
                    left: Twips(tx),
                    top: Twips(ty + (side - text_h) / 2),
                    width: Twips(side),
                    height: Twips(text_h),
                },
                text: code.to_string(),
                font: FontSpec {
                    family: "Arial".into(),
                    size_pt: label_pt,
                    bold: by_code.contains_key(code),
                    ..Default::default()
                },
                color: ink,
                align: TextAlign::Center,
                rotation: 0.0,
                metrics: None,
                character_spacing: Twips(0),
                source: src(),
            }));
        }
        emit_map_legend(
            &mut ops,
            rl + rw - legend_w,
            body_top,
            legend_w,
            body_h,
            tile_lo,
            tile_hi,
            true,
            &src,
        );
    } else {
        // Generic regional choropleth bars (sorted descending by value, top 20 regions).
        let mut ranked: Vec<(&str, f64)> = data.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked.truncate(20);
        let n = ranked.len() as i32;
        let pitch = (body_h / n).max(140);
        let bar_h = (pitch * 3 / 5).max(80);
        let label_w = (body_w / 3).clamp(600, 2200);
        let val_w = 900.min(body_w / 4);
        let bar_area_w = (body_w - label_w - val_w - 80).max(1);
        let span = hi.abs().max(lo.abs()).max(1e-9);

        for (i, &(name, val)) in ranked.iter().enumerate() {
            let y = body_top + i as i32 * pitch;
            if y + bar_h > body_top + body_h {
                break;
            }
            let t = tier_index(val, lo, hi);
            let bw = ((val.abs() / span) * bar_area_w as f64).round().max(30.0) as i32;
            ops.push(DrawOp::Text(TextRun {
                bounds: Rect {
                    left: Twips(body_left),
                    top: Twips(y),
                    width: Twips((label_w - 40).max(1)),
                    height: Twips(bar_h.max(160)),
                },
                text: name.to_string(),
                font: FontSpec {
                    family: "Arial".into(),
                    size_pt: 7.5,
                    ..Default::default()
                },
                color: LABEL,
                align: TextAlign::Right,
                rotation: 0.0,
                metrics: None,
                character_spacing: Twips(0),
                source: src(),
            }));
            ops.push(DrawOp::Rect(RectOp {
                bounds: Rect {
                    left: Twips(body_left + label_w),
                    top: Twips(y + 10),
                    width: Twips(bw),
                    height: Twips((bar_h - 20).max(40)),
                },
                fill: Some(RAMP[t].into()),
                stroke: Some(Stroke {
                    color: TILE_BORDER,
                    width: Twips(8),
                    style: rpt_pages::LineStyle::Single,
                }),
                corner_radius: Twips(15),
                source: src(),
            }));
            ops.push(DrawOp::Text(TextRun {
                bounds: Rect {
                    left: Twips(body_left + label_w + bw + 40),
                    top: Twips(y),
                    width: Twips(val_w),
                    height: Twips(bar_h.max(160)),
                },
                text: fmt_val(val),
                font: FontSpec {
                    family: "Arial".into(),
                    size_pt: 7.5,
                    ..Default::default()
                },
                color: LABEL,
                align: TextAlign::Left,
                rotation: 0.0,
                metrics: None,
                character_spacing: Twips(0),
                source: src(),
            }));
        }
        emit_map_legend(
            &mut ops,
            rl + rw - legend_w,
            body_top,
            legend_w,
            body_h,
            lo,
            hi,
            false,
            &src,
        );
    }

    ops
}

/// Draw the 5-tier choropleth range legend in the reserved right-hand strip.
#[allow(clippy::too_many_arguments)]
fn emit_map_legend(
    ops: &mut Vec<DrawOp>,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    lo: f64,
    hi: f64,
    include_no_data: bool,
    src: &dyn Fn() -> Option<ObjectRef>,
) {
    if width <= 0 || height < 600 {
        return;
    }
    let swatch = 160;
    let row_h = 220;
    let step = (hi - lo) / RAMP.len() as f64;
    let rows = RAMP.len() + usize::from(include_no_data);
    let total_h = rows as i32 * row_h;
    let mut y = top + (height - total_h).max(0) / 2;

    // Show highest tier first (top = highest values, bottom = lowest values).
    for i in (0..RAMP.len()).rev() {
        let low_v = lo + i as f64 * step;
        let high_v = lo + (i + 1) as f64 * step;
        let label = if (hi - lo).abs() <= f64::EPSILON {
            fmt_val(lo)
        } else {
            format!("{} – {}", fmt_val(low_v), fmt_val(high_v))
        };
        ops.push(DrawOp::Rect(RectOp {
            bounds: Rect {
                left: Twips(left + 40),
                top: Twips(y + 20),
                width: Twips(swatch),
                height: Twips(swatch),
            },
            fill: Some(RAMP[i].into()),
            stroke: Some(Stroke {
                color: TILE_BORDER,
                width: Twips(8),
                style: rpt_pages::LineStyle::Single,
            }),
            corner_radius: Twips(0),
            source: src(),
        }));
        ops.push(DrawOp::Text(TextRun {
            bounds: Rect {
                left: Twips(left + swatch + 90),
                top: Twips(y + 10),
                width: Twips((width - swatch - 130).max(1)),
                height: Twips(row_h),
            },
            text: label,
            font: FontSpec {
                family: "Arial".into(),
                size_pt: 7.0,
                ..Default::default()
            },
            color: LABEL,
            align: TextAlign::Left,
            rotation: 0.0,
            metrics: None,
            character_spacing: Twips(0),
            source: src(),
        }));
        y += row_h;
    }
    if include_no_data {
        ops.push(DrawOp::Rect(RectOp {
            bounds: Rect {
                left: Twips(left + 40),
                top: Twips(y + 20),
                width: Twips(swatch),
                height: Twips(swatch),
            },
            fill: Some(NO_DATA_FILL.into()),
            stroke: Some(Stroke {
                color: TILE_BORDER,
                width: Twips(8),
                style: rpt_pages::LineStyle::Single,
            }),
            corner_radius: Twips(0),
            source: src(),
        }));
        ops.push(DrawOp::Text(TextRun {
            bounds: Rect {
                left: Twips(left + swatch + 90),
                top: Twips(y + 10),
                width: Twips((width - swatch - 130).max(1)),
                height: Twips(row_h),
            },
            text: "No data".to_string(),
            font: FontSpec {
                family: "Arial".into(),
                size_pt: 7.0,
                ..Default::default()
            },
            color: AXIS,
            align: TextAlign::Left,
            rotation: 0.0,
            metrics: None,
            character_spacing: Twips(0),
            source: src(),
        }));
    }
}

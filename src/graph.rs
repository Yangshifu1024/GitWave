//! Edge routing and geometry matching the v0.12.2 History SVG rows.
use gitwave_core::domain::history::CommitSummary;
pub use gitwave_core::domain::history_graph::{RowArt, route};
use gpui_kit::{prelude::*, *};

pub const HEIGHT: f32 = 28.;
const RADIUS: f32 = 3.2;

pub fn lane_x(lane: u32) -> f32 {
    8. + 18. * lane as f32
}

// Native Blue light lane colors, matching the CSS sRGB mixes.
fn lane_color(lane: u32) -> Hsla {
    let swatches = [
        0x46719d, 0x796290, 0x4c7f76, 0x907546, 0x966372, 0x587488, 0x767d4a, 0x56729e, 0x746c93,
    ];
    rgb(swatches[lane as usize % swatches.len()]).into()
}

fn pixel_spans(start: f32, end: f32) -> [(f32, f32); 3] {
    let first_whole = start.ceil();
    let last_whole = end.floor();
    [
        (start.floor(), first_whole),
        (first_whole, last_whole),
        (first_whole.max(last_whole), end.ceil()),
    ]
}

fn axis_coverage(center: f32, start: f32, end: f32) -> (bool, f32, f32) {
    let inside = start <= center && center < end;
    let overlap = end.min(center + 0.5) - start.max(center - 0.5);
    let edge_distance = (center - start).abs().min((center - end).abs());
    (inside, overlap.max(0.), (1. - 2. * edge_distance).max(0.))
}

fn paint_vertical_stroke(
    window: &mut Window,
    from: Point<Pixels>,
    to: Point<Pixels>,
    stroke: Pixels,
    tint: Hsla,
) {
    // GPUI snaps quads to device pixels. Draw the fractional edges with the
    // path renderer's two-axis coverage so the lane retains its stroke color.
    let scale = window.scale_factor();
    let left = f32::from(from.x - stroke / 2.) * scale;
    let right = f32::from(from.x + stroke / 2.) * scale;
    let top = f32::from(from.y) * scale;
    let bottom = f32::from(to.y) * scale;
    for (x, x_end) in pixel_spans(left, right).into_iter().filter(|(a, b)| a < b) {
        let (inside_x, coverage_x, weight_x) = axis_coverage(x + 0.5, left, right);
        for (y, y_end) in pixel_spans(top, bottom).into_iter().filter(|(a, b)| a < b) {
            let (inside_y, coverage_y, weight_y) = axis_coverage(y + 0.5, top, bottom);
            let (along_x, near_x) = if inside_y {
                (coverage_x, weight_x)
            } else {
                (0., 0.)
            };
            let (along_y, near_y) = if inside_x {
                (coverage_y, weight_y)
            } else {
                (0., 0.)
            };
            let coverage = ((along_x * near_x + along_y * near_y)
                / (near_x + near_y).max(1. / 65536.))
            .max(along_x.min(along_y));
            window.paint_quad(fill(
                Bounds::from_corners(
                    point(px(x / scale), px(y / scale)),
                    point(px(x_end / scale), px(y_end / scale)),
                ),
                tint.opacity(coverage),
            ));
        }
    }
}

pub fn cell(
    commit: &CommitSummary,
    art: RowArt,
    width: f32,
    head: bool,
) -> impl IntoElement + use<> {
    let lane = commit.lane;
    let parents = commit.parents.len();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |lane, y| bounds.origin + point(px(lane_x(lane)), px(y));
            let color = if head {
                rgb(crate::palette::accent()).into()
            } else {
                lane_color(lane)
            };
            let line = |from: Point<Pixels>,
                        to: Point<Pixels>,
                        controls: Option<(Point<Pixels>, Point<Pixels>)>,
                        tint: Hsla,
                        window: &mut Window| {
                let stroke = px(1.5);
                if cfg!(target_os = "linux") && controls.is_none() && from.x == to.x {
                    paint_vertical_stroke(window, from, to, stroke, tint);
                    return;
                }
                let mut path = PathBuilder::stroke(stroke);
                path.move_to(from);
                if let Some((a, b)) = controls {
                    path.cubic_bezier_to(to, a, b);
                } else {
                    path.line_to(to);
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint);
                }
            };
            for &l in &art.through {
                line(at(l, 0.), at(l, HEIGHT), None, lane_color(l), window);
            }
            for &l in &art.incoming {
                let controls = (l != lane).then(|| (at(l, 7.), at(lane, 7.)));
                line(
                    at(l, 0.),
                    at(lane, 14. - RADIUS),
                    controls,
                    lane_color(l),
                    window,
                );
            }
            if parents > 0 {
                line(
                    at(lane, 14. + RADIUS),
                    at(lane, HEIGHT),
                    None,
                    color,
                    window,
                );
            }
            for &l in &art.outgoing {
                line(
                    at(lane, 14. + RADIUS),
                    at(l, HEIGHT),
                    Some((at(lane, HEIGHT * 0.7), at(l, HEIGHT * 0.7))),
                    color,
                    window,
                );
            }
            let mut circle = |radius: f32, background: Hsla, stroke: Hsla, weight: f32| {
                // SVG strokes straddle the radius. A GPUI quad places its border inside.
                let outer = px(radius + weight / 2.);
                let origin = at(lane, 14.) - point(outer, outer);
                window.paint_quad(quad(
                    Bounds::new(origin, size(outer * 2., outer * 2.)),
                    outer,
                    background,
                    px(weight),
                    stroke,
                    BorderStyle::Solid,
                ));
            };
            circle(
                if head { RADIUS + 1. } else { RADIUS },
                color,
                rgb(crate::palette::panel()).into(),
                1.5,
            );
            if head {
                circle(RADIUS + 3., transparent_black(), color, 1.5);
            } else if parents > 1 {
                circle(RADIUS + 2., transparent_black(), color.opacity(0.5), 1.);
            }
        },
    )
    .w(px(width))
    .h(px(HEIGHT))
    .flex_none()
}

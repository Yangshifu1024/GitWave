//! Edge routing and geometry matching the v0.12.2 History SVG rows.
use gitwave_core::domain::history::CommitSummary;
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;

pub const HEIGHT: f32 = 28.;
const RADIUS: f32 = 3.2;

pub fn lane_x(lane: u32) -> f32 {
    8. + 18. * lane as f32
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct RowArt {
    through: Vec<u32>,
    incoming: Vec<u32>,
    outgoing: Vec<u32>,
}

fn insert(lanes: &mut Vec<u32>, lane: u32) {
    if !lanes.contains(&lane) {
        lanes.push(lane);
    }
}

pub fn route(commits: &[CommitSummary]) -> Vec<RowArt> {
    let rows: HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(i, c)| (&c.sha, i))
        .collect();
    let mut art = vec![RowArt::default(); commits.len()];
    for (i, child) in commits.iter().enumerate() {
        for (k, &p) in child
            .parents
            .iter()
            .filter_map(|sha| rows.get(sha))
            .enumerate()
        {
            let target = commits[p].lane;
            let travel = if k == 0 { child.lane } else { target };
            if p > i {
                for row in &mut art[i + 1..p] {
                    insert(&mut row.through, travel);
                }
            }
            insert(&mut art[p].incoming, travel);
            if k > 0 {
                insert(&mut art[i].outgoing, target);
            }
        }
    }
    art
}

// Native Blue light lane colors, matching the CSS sRGB mixes.
fn lane_color(lane: u32) -> Hsla {
    let swatches = [
        0x46719d, 0x796290, 0x4c7f76, 0x907546, 0x966372, 0x587488, 0x767d4a, 0x56729e, 0x746c93,
    ];
    rgb(swatches[lane as usize % swatches.len()]).into()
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
            let line = |from, to, controls: Option<(_, _)>, tint: Hsla, window: &mut Window| {
                let mut path = PathBuilder::stroke(px(1.5));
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

#[cfg(test)]
mod tests {
    use super::{RowArt, route};
    use gitwave_core::domain::history::CommitSummary;

    fn commit(sha: &str, lane: u32, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            sha: sha.into(),
            lane,
            parents: parents.iter().map(|p| (*p).into()).collect(),
            author: String::new(),
            author_email: String::new(),
            message_summary: String::new(),
            time: 0,
            refs: vec![],
        }
    }

    #[test]
    fn additional_parent_curves_out_and_continues_through_intermediate_rows() {
        let commits = [
            commit("merge", 0, &["main", "topic"]),
            commit("main", 0, &["base"]),
            commit("topic", 1, &["base"]),
            commit("base", 0, &[]),
        ];
        let art = route(&commits);
        assert_eq!(art[0].outgoing, [1]);
        assert_eq!(art[1].through, [1]);
        assert_eq!(art[2].incoming, [1]);
        assert_eq!(art[3].incoming, [0, 1]);
        assert_eq!(route(&commits[..1]), [RowArt::default()]);
    }
}

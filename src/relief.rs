// SPDX-License-Identifier: GPL-3.0-only
//! Relief cuts of an unfolded blank.
//!
//! A sheet tears where a bend ends beside material that stays flat, and
//! where two bends meet in a corner. Both places are inner corners of the
//! blank's outline that touch a bend zone, so that is what is looked for: at
//! a corner touching one zone a slot is cut beside the flange, past the zone
//! into the flat; at one touching two zones, a square or a hole over the
//! point their bend lines meet in. A part modelled with its reliefs has no
//! such corners and is left as it is.
//!
//! The cuts are taken out of the outline itself, so the blank stays one
//! closed contour (the boolean of the `cavalier_contours` crate keeps its
//! arcs).

use cavalier_contours::polyline::{BooleanOp, PlineSource, PlineSourceMut, Polyline};

use crate::unfold::{add2, area, clip_lines, cross2, dot2, left, scale2, sub2, Blank, Contour, V2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
    None,
    Square,
    Round,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::None, Shape::Square, Shape::Round];
    pub const LABELS: [&'static str; 3] = ["None", "Square", "Round"];

    pub fn key(self) -> &'static str {
        match self {
            Shape::None => "none",
            Shape::Square => "square",
            Shape::Round => "round",
        }
    }
    pub fn from_key(key: &str) -> Option<Shape> {
        Shape::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// The relief cuts asked for; a width or depth of 0 is worked out.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Relief {
    pub shape: Shape,
    pub width: f64,
    /// Into the flat, from where the bend zone starts.
    pub depth: f64,
}

/// Lengths nearer than this are the same, mm.
const TOL: f64 = 1e-2;
/// The narrowest slot a laser cuts well, mm.
const NARROWEST: f64 = 1.0;

/// A bend zone at a corner of the outline.
struct Touch {
    bend: usize,
    /// A point of the bend line and its direction.
    on: V2,
    along: V2,
    /// Half the width of the zone.
    half: f64,
    /// The corner across the bend line, and which way the flange ends.
    across: f64,
    away: f64,
}

/// The bend zones the point `p` touches at an end of their bend lines.
fn touches(blank: &Blank, p: V2) -> Vec<Touch> {
    let mut out = Vec::new();
    for (bend, b) in blank.bends.iter().enumerate() {
        let half = b.fold.allowance / 2.0;
        for [from, to] in &b.lines {
            let d = sub2(*to, *from);
            let long = dot2(d, d).sqrt();
            if long < TOL {
                continue;
            }
            let along = scale2(d, 1.0 / long);
            let q = sub2(p, *from);
            let across = dot2(q, left(along));
            let at = dot2(q, along);
            let near = 2.0 * half + TOL;
            let away = if (at - long).abs() < near.min(long / 2.0) {
                1.0
            } else if at.abs() < near.min(long / 2.0) {
                -1.0
            } else {
                continue;
            };
            if across.abs() <= half + TOL {
                out.push(Touch {
                    bend,
                    on: *from,
                    along,
                    half,
                    across,
                    away,
                });
                break;
            }
        }
    }
    out
}

fn pline(vertices: &[(V2, f64)]) -> Polyline<f64> {
    let mut out = Polyline::new_closed();
    for ([x, y], bulge) in vertices {
        out.add(*x, *y, *bulge);
    }
    out
}

/// The shape to cut at the corner `p`.
fn cutter(blank: &Blank, p: V2, at: &[Touch], relief: Relief) -> Polyline<f64> {
    let t = blank.thickness;
    let width = if relief.width > 0.0 {
        relief.width
    } else {
        t.max(NARROWEST)
    };
    if let [a, b, ..] = at {
        let turn = cross2(a.along, b.along);
        if turn.abs() > 0.1 {
            // Where the two bend lines meet.
            let s = cross2(sub2(b.on, a.on), b.along) / turn;
            let centre = add2(a.on, scale2(a.along, s));
            if relief.shape == Shape::Round {
                let d = sub2(p, centre);
                let r = dot2(d, d).sqrt() + width / 2.0;
                return pline(&[
                    (add2(centre, [r, 0.0]), 1.0),
                    (add2(centre, [-r, 0.0]), 1.0),
                ]);
            }
            let r = a.half.max(b.half) + width / 2.0;
            let (u, v) = (scale2(a.along, r), scale2(left(a.along), r));
            let corner = |x: f64, y: f64| (add2(centre, add2(scale2(u, x), scale2(v, y))), 0.0);
            return pline(&[
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ]);
        }
    }
    let touch = &at[0];
    let radius = blank.bends[touch.bend].fold.radius;
    let depth = if relief.depth > 0.0 {
        relief.depth
    } else {
        radius + t
    };
    // Out of the zone, into the flat the flange bends up from.
    let side = if touch.across < 0.0 { -1.0 } else { 1.0 };
    let inward = scale2(left(touch.along), side);
    let beside = scale2(touch.along, touch.away);
    let past = touch.half - touch.across.abs() + depth;
    let at = |x: f64, y: f64| add2(p, add2(scale2(beside, x), scale2(inward, y)));
    // It starts a little outside, so it opens into the outline.
    let start = -0.5 * t;
    let mut ring = if relief.shape == Shape::Round {
        let straight = (past - width / 2.0).max(0.0);
        // The half circle at the closed end turns with the ring.
        let ccw = cross2(beside, inward) > 0.0;
        vec![
            (at(0.0, start), 0.0),
            (at(width, start), 0.0),
            (at(width, straight), if ccw { 1.0 } else { -1.0 }),
            (at(0.0, straight), 0.0),
        ]
    } else {
        vec![
            (at(0.0, start), 0.0),
            (at(width, start), 0.0),
            (at(width, past), 0.0),
            (at(0.0, past), 0.0),
        ]
    };
    if cross2(beside, inward) < 0.0 {
        // Counter-clockwise: the bulges belong to the segments, not the points.
        let n = ring.len();
        ring = (0..n)
            .map(|k| {
                let here = ring[(n - k) % n].0;
                let bulge = ring[(n - k + n - 1) % n].1;
                (here, -bulge)
            })
            .collect();
    }
    pline(&ring)
}

/// Cuts the reliefs into the outline, and says in the blank's warnings what
/// was done or is missing.
pub fn relieve(blank: &mut Blank, relief: Relief) -> Result<(), String> {
    let Contour::Path(outline) = &blank.outer else {
        return Ok(());
    };
    let ring: Vec<V2> = outline.iter().map(|(p, _)| *p).collect();
    let turned = area(&blank.outer.points()).signum();
    let n = ring.len();
    let corners: Vec<(V2, Vec<Touch>)> = (0..n)
        .filter(|&k| {
            let (a, b) = (
                sub2(ring[k], ring[(k + n - 1) % n]),
                sub2(ring[(k + 1) % n], ring[k]),
            );
            let bend = cross2(a, b) * turned / (dot2(a, a) * dot2(b, b)).sqrt().max(1e-12);
            bend < -0.05
        })
        .map(|k| (ring[k], touches(blank, ring[k])))
        .filter(|(_, at)| !at.is_empty())
        .collect();
    if corners.is_empty() {
        return Ok(());
    }
    let s = if corners.len() == 1 { "" } else { "s" };
    if relief.shape == Shape::None {
        blank.warnings.push(format!(
            "The sheet can tear in {} place{s} where a bend ends beside flat material or meets \
             another bend. Choose a relief cut.",
            corners.len()
        ));
        return Ok(());
    }
    if [relief.width, relief.depth]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0)
    {
        return Err("the relief cuts' width and depth must be 0 (automatic) or more".into());
    }
    let before = area(&blank.outer.points()).abs();
    let mut shape = pline(outline);
    for (p, at) in &corners {
        let result = shape.boolean(&cutter(blank, *p, at, relief), BooleanOp::Not);
        let mut left: Vec<Polyline<f64>> = result.pos_plines.into_iter().map(|r| r.pline).collect();
        left.sort_by(|a, b| b.area().abs().total_cmp(&a.area().abs()));
        if left.is_empty() || left.iter().skip(1).any(|p| p.area().abs() > TOL) {
            return Err(
                "the relief cuts would cut the blank in pieces: make them narrower or less deep"
                    .into(),
            );
        }
        shape = left.swap_remove(0);
    }
    blank.outer = Contour::Path(
        shape
            .iter_vertexes()
            .map(|v| ([v.x, v.y], v.bulge))
            .collect(),
    );
    blank.area -= before - area(&blank.outer.points()).abs();
    clip_lines(blank);
    blank.warnings.push(format!(
        "{} relief cut{s} added ({}).",
        corners.len(),
        Shape::LABELS[relief.shape as usize].to_lowercase()
    ));
    Ok(())
}

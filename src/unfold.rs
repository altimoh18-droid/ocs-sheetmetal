// SPDX-License-Identifier: GPL-3.0-only
//! The flat blank of a bent 3D part.
//!
//! A sheet part has two skins, a thickness apart, joined by its narrow edge
//! faces. The blank is one skin laid flat: starting from the largest flat
//! face, the walk crosses each bend to the next flange and lays it down
//! beside the one before, the bend zone as wide as its bend allowance. A bend
//! is a round one (a cylinder whose other skin is the same cylinder a
//! thickness away, unfolded with the radius it is modelled with) or a sharp
//! corner (bent with the shop's radius, its flanges losing their setbacks as
//! in `profile.rs`). Everything the skin is bounded by, holes included, is
//! carried along and becomes the cut contours.
//!
//! What cannot be laid flat is refused in words; what was assumed is said in
//! [`Blank::warnings`].

use std::collections::{HashMap, HashSet, VecDeque};

use crate::bend::{fold, Fold, Method};
use crate::solid::{add, cross, dot, length, scale, sub, unit, Curve, Side, Solid, Surface, V3};
use crate::table::short;

pub type V2 = [f64; 2];

pub(crate) fn add2(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}
pub(crate) fn sub2(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub(crate) fn scale2(a: V2, k: f64) -> V2 {
    [a[0] * k, a[1] * k]
}
pub(crate) fn dot2(a: V2, b: V2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub(crate) fn cross2(a: V2, b: V2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub(crate) fn left(a: V2) -> V2 {
    [-a[1], a[0]]
}
fn dist2(a: V2, b: V2) -> f64 {
    let d = sub2(a, b);
    dot2(d, d).sqrt()
}

/// Lengths nearer than this are the same, mm.
const TOL: f64 = 1e-4;
/// Directions nearer than this are the same (sine of the angle between).
const DIR_TOL: f64 = 1e-5;

/// A closed contour of the blank.
#[derive(Debug, Clone, PartialEq)]
pub enum Contour {
    Circle {
        center: V2,
        radius: f64,
    },
    /// Vertices, each with the bulge of the segment to the next.
    Path(Vec<(V2, f64)>),
}

impl Contour {
    /// The contour as straight pieces (not repeating the first point).
    pub fn points(&self) -> Vec<V2> {
        match self {
            Contour::Circle { center, radius } => (0..72)
                .map(|k| {
                    let (s, c) = (f64::from(k) * std::f64::consts::TAU / 72.0).sin_cos();
                    add2(*center, [radius * c, radius * s])
                })
                .collect(),
            Contour::Path(vertices) => {
                let mut out = Vec::new();
                for (k, (a, bulge)) in vertices.iter().enumerate() {
                    let b = vertices[(k + 1) % vertices.len()].0;
                    out.push(*a);
                    if bulge.abs() > 1e-12 {
                        let sweep = 4.0 * bulge.atan();
                        let chord = sub2(b, *a);
                        // The centre lies off the chord's middle.
                        let off = 0.5 / (sweep / 2.0).tan();
                        let centre = add2(add2(*a, scale2(chord, 0.5)), scale2(left(chord), off));
                        let steps = ((sweep.abs().to_degrees() / 5.0).ceil() as usize).max(2);
                        for i in 1..steps {
                            let (s, c) = (sweep * i as f64 / steps as f64).sin_cos();
                            let r = sub2(*a, centre);
                            out.push(add2(centre, [r[0] * c - r[1] * s, r[0] * s + r[1] * c]));
                        }
                    }
                }
                out
            }
        }
    }

    fn moved(&mut self, by: V2) {
        match self {
            Contour::Circle { center, .. } => *center = add2(*center, by),
            Contour::Path(v) => v.iter_mut().for_each(|(p, _)| *p = add2(*p, by)),
        }
    }
}

/// Signed area of a ring (counter-clockwise positive).
pub(crate) fn area(ring: &[V2]) -> f64 {
    (0..ring.len())
        .map(|k| cross2(ring[k], ring[(k + 1) % ring.len()]))
        .sum::<f64>()
        / 2.0
}

/// A bend of the blank.
#[derive(Debug, Clone, PartialEq)]
pub struct BlankBend {
    pub number: usize,
    /// Towards the side the blank is seen from.
    pub up: bool,
    pub fold: Fold,
    /// The bend line, in as many pieces as the material has there.
    pub lines: Vec<[V2; 2]>,
    /// Where the bend zone starts and ends.
    pub tangents: Vec<[V2; 2]>,
    /// Modelled as a sharp corner, so bent with the shop's radius.
    pub sharp: bool,
}

/// The flat blank, its lower left corner at the origin.
#[derive(Debug, Clone, PartialEq)]
pub struct Blank {
    pub thickness: f64,
    pub outer: Contour,
    pub inner: Vec<Contour>,
    pub bends: Vec<BlankBend>,
    /// Length and height of the box round the blank.
    pub size: V2,
    /// Area of the blank, cut-outs taken off.
    pub area: f64,
    /// The box round the bent part, to its outside: the longer and the
    /// shorter side along the largest flat, and the height over it.
    pub finished: V3,
    pub warnings: Vec<String>,
}

/// How a face is laid flat.
#[derive(Debug, Clone, Copy)]
enum Laid {
    Plane {
        from: V3,
        u: V3,
        v: V3,
        to: V2,
        ex: V2,
    },
    /// Part of the round bend of this index.
    Round(usize),
}

/// A bend on its way flat.
#[derive(Debug, Clone)]
struct Round {
    origin: V3,
    axis: V3,
    /// From the axis to the line the bend starts at.
    radial: V3,
    /// Which way round the axis it goes.
    sense: f64,
    /// Where `origin`'s height on the start line goes, and the flat
    /// directions of the axis and across the bend.
    to: V2,
    along: V2,
    across: V2,
    theta: f64,
    width: f64,
}

impl Round {
    fn angle(&self, p: V3) -> f64 {
        let q = sub(p, self.origin);
        let r = sub(q, scale(self.axis, dot(q, self.axis)));
        let y = scale(cross(self.axis, self.radial), self.sense);
        let a = dot(r, y)
            .atan2(dot(r, self.radial))
            .rem_euclid(std::f64::consts::TAU);
        // Just short of the start line is on it.
        if a > std::f64::consts::TAU - 1e-4 {
            0.0
        } else {
            a
        }
    }
    fn lay(&self, p: V3) -> V2 {
        let height = dot(sub(p, self.origin), self.axis);
        let x = self.width * self.angle(p) / self.theta;
        add2(
            self.to,
            add2(scale2(self.along, height), scale2(self.across, x)),
        )
    }
}

/// A piece of a cut contour, walked with the material on its left.
#[derive(Debug, Clone)]
struct Piece {
    points: Vec<V2>,
    /// The arc it is, if it is one: centre and signed sweep.
    arc: Option<(V2, f64)>,
}

impl Piece {
    fn line(a: V2, b: V2) -> Piece {
        Piece {
            points: vec![a, b],
            arc: None,
        }
    }
    fn first(&self) -> V2 {
        self.points[0]
    }
    fn last(&self) -> V2 {
        self.points[self.points.len() - 1]
    }
}

/// A sharp corner laid flat, between the faces `a` and `b` over `edge`.
struct Sharp {
    edge: usize,
    a: usize,
    b: usize,
    setback: f64,
}

struct Walk<'a> {
    solid: &'a Solid,
    thickness: f64,
    method: &'a Method,
    radius: f64,
    laid: Vec<Option<Laid>>,
    rounds: Vec<Round>,
    sharps: Vec<Sharp>,
    bends: Vec<BlankBend>,
}

/// The corner radius the material method gives no answer for is the user's
/// to know: the bend's own words, with which bend it is.
fn at_bend(number: usize) -> impl Fn(String) -> String {
    move |e| format!("bend {number}: {e}")
}

impl Solid {
    fn plane(&self, face: usize) -> Option<(V3, V3)> {
        match self.faces[face].surface {
            Surface::Plane { origin, normal } => Some((origin, normal)),
            _ => None,
        }
    }

    fn face_points(&self, face: usize) -> impl Iterator<Item = V3> + '_ {
        self.faces[face]
            .loops
            .iter()
            .flatten()
            .flat_map(|side| self.edges[side.edge].points())
    }

    /// How far a face reaches along `dir`.
    fn extent(&self, face: usize, dir: V3) -> f64 {
        let (lo, hi) = self
            .face_points(face)
            .map(|p| dot(p, dir))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            });
        hi - lo
    }

    /// The other face of the edge `edge` seen from `face`.
    fn across(&self, edge: usize, face: usize) -> Option<usize> {
        match self.edges[edge].faces[..] {
            [a, b] if a == face && b != face => Some(b),
            [a, b] if b == face && a != face => Some(a),
            _ => None,
        }
    }

    /// The direction of a straight edge.
    fn straight(&self, edge: usize) -> Option<V3> {
        let e = &self.edges[edge];
        (e.curve == Curve::Line).then(|| unit(sub(e.end, e.start)))
    }

    fn plane_area(&self, face: usize) -> f64 {
        let Some((_, normal)) = self.plane(face) else {
            return 0.0;
        };
        let mut sum = [0.0; 3];
        for ring in &self.faces[face].loops {
            for side in ring {
                let mut points = self.edges[side.edge].points();
                if !side.forward {
                    points.reverse();
                }
                for pair in points.windows(2) {
                    sum = add(sum, cross(pair[0], pair[1]));
                }
            }
        }
        dot(sum, normal) / 2.0
    }

    /// How wide a flat face is on average: a strip's width, however it winds.
    fn mean_width(&self, face: usize) -> f64 {
        let round: f64 = self.faces[face]
            .loops
            .iter()
            .flatten()
            .flat_map(|side| {
                let points = self.edges[side.edge].points();
                points
                    .windows(2)
                    .map(|w| length(sub(w[1], w[0])))
                    .collect::<Vec<_>>()
            })
            .sum();
        2.0 * self.plane_area(face) / round.max(TOL)
    }

    /// The flat faces opposite `face` through the material, nearest first.
    fn opposite(&self, face: usize) -> Vec<(f64, usize)> {
        let Some((origin, normal)) = self.plane(face) else {
            return Vec::new();
        };
        let u = unit(cross(
            normal,
            if normal[0].abs() < 0.8 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        ));
        let v = cross(normal, u);
        let span = |f: usize| {
            self.face_points(f).fold(
                [
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ],
                |s, p| {
                    let (x, y) = (dot(p, u), dot(p, v));
                    [s[0].min(x), s[1].max(x), s[2].min(y), s[3].max(y)]
                },
            )
        };
        let mut own = None;
        let mut found = Vec::new();
        for other in 0..self.faces.len() {
            let Some((at, facing)) = self.plane(other) else {
                continue;
            };
            let deep = dot(sub(origin, at), normal);
            if dot(facing, normal) > -1.0 + DIR_TOL || deep < TOL {
                continue;
            }
            let a = *own.get_or_insert_with(|| span(face));
            let b = span(other);
            let over = |lo: usize| a[lo + 1].min(b[lo + 1]) - a[lo].max(b[lo]);
            if over(0) > TOL && over(2) > TOL {
                found.push((deep, other));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found
    }
}

impl Walk<'_> {
    fn same(&self, a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3 * self.thickness + TOL
    }

    /// The face a thickness behind a flat face, if it is a skin.
    fn behind(&self, face: usize) -> Option<usize> {
        self.solid
            .opposite(face)
            .into_iter()
            .find(|(deep, _)| self.same(*deep, self.thickness))
            .map(|(_, other)| other)
    }

    /// The inside radius of the bend a cylinder face is one skin of.
    fn bend_radius(&self, face: usize) -> Option<f64> {
        let Surface::Cylinder {
            origin,
            axis,
            radius,
            convex,
        } = self.solid.faces[face].surface
        else {
            return None;
        };
        let wanted = if convex {
            radius - self.thickness
        } else {
            radius + self.thickness
        };
        // A bend without an inside radius has only its outer cylinder.
        if convex && self.same(wanted, 0.0) {
            return Some(0.0);
        }
        self.solid
            .faces
            .iter()
            .any(|other| match other.surface {
                Surface::Cylinder {
                    origin: o,
                    axis: a,
                    radius: r,
                    convex: c,
                } => {
                    let off = sub(o, origin);
                    c != convex
                        && self.same(r, wanted)
                        && length(cross(a, axis)) < DIR_TOL
                        && length(sub(off, scale(axis, dot(off, axis)))) < 1e-2 * self.thickness
                }
                _ => false,
            })
            .then_some(if convex { wanted } else { radius })
    }

    /// The cylinder faces that make one bend with `face`.
    fn round_faces(&self, face: usize) -> Vec<usize> {
        let mut out = vec![face];
        let mut next = 0;
        while next < out.len() {
            for side in self.solid.faces[out[next]].loops.iter().flatten() {
                if let Some(other) = self.solid.across(side.edge, out[next]) {
                    if !out.contains(&other)
                        && self.same_cylinder(face, other)
                        && self.solid.straight(side.edge).is_some()
                    {
                        out.push(other);
                    }
                }
            }
            next += 1;
        }
        out
    }

    fn same_cylinder(&self, a: usize, b: usize) -> bool {
        match (&self.solid.faces[a].surface, &self.solid.faces[b].surface) {
            (
                Surface::Cylinder {
                    origin,
                    axis,
                    radius,
                    convex,
                },
                Surface::Cylinder {
                    origin: o,
                    axis: x,
                    radius: r,
                    convex: c,
                },
            ) => {
                let off = sub(*o, *origin);
                convex == c
                    && (radius - r).abs() < TOL
                    && length(cross(*axis, *x)) < DIR_TOL
                    && length(sub(off, scale(*axis, dot(off, *axis)))) < TOL
            }
            _ => false,
        }
    }

    fn lay(&self, face: usize, p: V3) -> V2 {
        match self.laid[face].expect("only faces laid flat are asked for") {
            Laid::Plane { from, u, v, to, ex } => {
                let q = sub(p, from);
                add2(to, add2(scale2(ex, dot(q, u)), scale2(left(ex), dot(q, v))))
            }
            Laid::Round(k) => self.rounds[k].lay(p),
        }
    }

    /// Lays the flat face `face` so that `p` goes to `to` and the direction
    /// `u` in it to `ex`.
    fn lay_plane(&mut self, face: usize, p: V3, u: V3, to: V2, ex: V2) {
        let normal = self.solid.plane(face).expect("a flat face").1;
        self.laid[face] = Some(Laid::Plane {
            from: p,
            u,
            v: cross(normal, u),
            to,
            ex,
        });
    }

    /// The flat direction `d` of the plane `face` takes.
    fn turn(&self, face: usize, d: V3) -> V2 {
        let Some(Laid::Plane { u, v, ex, .. }) = self.laid[face] else {
            unreachable!("only flat faces have one direction")
        };
        add2(scale2(ex, dot(d, u)), scale2(left(ex), dot(d, v)))
    }

    /// Crosses `side` of the laid flat face `face` where a bend starts there.
    fn cross(
        &mut self,
        face: usize,
        side: Side,
        queue: &mut VecDeque<usize>,
    ) -> Result<(), String> {
        let solid = self.solid;
        let Some(other) = solid.across(side.edge, face) else {
            return Ok(());
        };
        let Some(dir) = solid.straight(side.edge) else {
            return Ok(());
        };
        if self.laid[other].is_some() {
            return Ok(());
        }
        let normal = solid.plane(face).expect("a flat face").1;
        // Along the loop, and out of the face over the edge.
        let along = if side.forward { dir } else { scale(dir, -1.0) };
        let out = cross(along, normal);
        let p = solid.edges[side.edge].start;
        let number = self.bends.len() + 1;
        match solid.faces[other].surface {
            Surface::Plane { normal: next, .. } => {
                let turned = cross(normal, next);
                if length(turned) < DIR_TOL && dot(normal, next) > 0.0 {
                    // The same flat, in two faces.
                    let (to, ex) = (self.lay(face, p), self.turn(face, dir));
                    self.lay_plane(other, p, dir, to, ex);
                    queue.push_back(other);
                    return Ok(());
                }
                // A narrow edge face is as wide as the sheet is thick.
                if solid.extent(other, cross(next, dir)) < 1.02 * self.thickness
                    || self.behind(other).is_none()
                {
                    return Ok(());
                }
                let angle = dot(normal, next).clamp(-1.0, 1.0).acos();
                // The next flange falls away from the viewer on an outside corner.
                let convex = dot(out, next) > 0.0;
                let inside = if self.sharp_inside(side.edge) {
                    0.0
                } else {
                    self.radius
                };
                let f = fold(self.method, self.thickness, inside, angle.to_degrees())
                    .map_err(at_bend(number))?;
                let reach = inside + if convex { self.thickness } else { 0.0 };
                let setback = reach * (angle / 2.0).tan();
                let (d, ex) = (self.turn(face, out), self.turn(face, dir));
                let to = add2(self.lay(face, p), scale2(d, f.allowance - 2.0 * setback));
                // Where the zone starts on this face, and its middle and end.
                let height = length(sub(solid.edges[side.edge].end, p));
                let line = |x: f64| {
                    let a = add2(self.lay(face, p), scale2(d, x - setback));
                    [a, add2(a, scale2(ex, height))]
                };
                self.add_bend(BlankBend {
                    number,
                    up: !convex,
                    fold: f,
                    lines: vec![line(f.allowance / 2.0)],
                    tangents: vec![line(0.0), line(f.allowance)],
                    sharp: inside > 0.0,
                });
                self.sharps.push(Sharp {
                    edge: side.edge,
                    a: face,
                    b: other,
                    setback,
                });
                self.lay_plane(other, p, dir, to, ex);
                queue.push_back(other);
            }
            Surface::Cylinder {
                origin,
                axis,
                convex,
                ..
            } => {
                if length(cross(axis, dir)) > DIR_TOL {
                    return Ok(());
                }
                let Some(inside) = self.bend_radius(other) else {
                    return Ok(());
                };
                let q = sub(p, origin);
                let radial = unit(sub(q, scale(axis, dot(q, axis))));
                let ex = self.turn(face, axis);
                let mut round = Round {
                    origin,
                    axis,
                    radial,
                    sense: dot(cross(axis, radial), out).signum(),
                    to: sub2(self.lay(face, p), scale2(ex, dot(q, axis))),
                    along: ex,
                    across: self.turn(face, out),
                    theta: 1.0,
                    width: 1.0,
                };
                let faces = self.round_faces(other);
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                round.theta = 0.0;
                for &f in &faces {
                    for p in solid.face_points(f) {
                        round.theta = round.theta.max(round.angle(p));
                        let height = dot(sub(p, origin), axis);
                        (lo, hi) = (lo.min(height), hi.max(height));
                    }
                }
                if round.theta < 1e-3 {
                    return Ok(());
                }
                let f = fold(
                    self.method,
                    self.thickness,
                    inside,
                    round.theta.to_degrees(),
                )
                .map_err(at_bend(number))?;
                round.width = f.allowance;
                let line = |x: f64| {
                    let a = add2(round.to, scale2(round.across, x));
                    [
                        add2(a, scale2(round.along, lo)),
                        add2(a, scale2(round.along, hi)),
                    ]
                };
                self.add_bend(BlankBend {
                    number,
                    up: !convex,
                    fold: f,
                    lines: vec![line(f.allowance / 2.0)],
                    tangents: vec![line(0.0), line(f.allowance)],
                    sharp: false,
                });
                let k = self.rounds.len();
                self.rounds.push(round);
                for &f in &faces {
                    self.laid[f] = Some(Laid::Round(k));
                }
                // The flanges the bend leads to.
                for &f in &faces {
                    for side in solid.faces[f].loops.iter().flatten() {
                        let Some(next) = solid.across(side.edge, f) else {
                            continue;
                        };
                        let Some(d) = solid.straight(side.edge) else {
                            continue;
                        };
                        let p = solid.edges[side.edge].start;
                        if self.laid[next].is_some() || !self.tangent(next, k, p) {
                            continue;
                        }
                        if self.behind(next).is_none() {
                            return Err(format!(
                                "the flange after bend {number} is not {} mm thick everywhere: \
                                 a blank needs one thickness",
                                short(self.thickness)
                            ));
                        }
                        let to = self.rounds[k].lay(p);
                        let ex = scale2(self.rounds[k].along, dot(d, axis));
                        self.lay_plane(next, p, d, to, ex);
                        queue.push_back(next);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Adds a bend, or its lines to the bend it goes on from: a hole or a
    /// notch across a bend leaves two pieces that are bent in one stroke.
    fn add_bend(&mut self, bend: BlankBend) {
        let [a, b] = bend.lines[0];
        let d = scale2(sub2(b, a), 1.0 / dist2(a, b).max(TOL));
        let same = self.bends.iter_mut().find(|other| {
            other.up == bend.up
                && (other.fold.angle_deg - bend.fold.angle_deg).abs() < 1e-3
                && (other.fold.radius - bend.fold.radius).abs() < TOL
                && other.lines[0]
                    .iter()
                    .all(|p| cross2(d, sub2(*p, a)).abs() < 10.0 * TOL)
        });
        match same {
            Some(other) => {
                other.lines.extend(bend.lines);
                other.tangents.extend(bend.tangents);
            }
            None => self.bends.push(bend),
        }
    }

    /// Whether the flat face runs on smoothly from the round bend at `p`.
    fn tangent(&self, face: usize, round: usize, p: V3) -> bool {
        let r = &self.rounds[round];
        let q = sub(p, r.origin);
        let radial = unit(sub(q, scale(r.axis, dot(q, r.axis))));
        self.solid
            .plane(face)
            .is_some_and(|(_, n)| length(cross(n, radial)) < 1e-3)
    }

    /// Whether the outside of the sharp corner at `edge` is rounded with the
    /// sheet's thickness: a real bend without an inside radius.
    fn sharp_inside(&self, edge: usize) -> bool {
        let p = self.solid.edges[edge].start;
        self.solid.faces.iter().any(|f| match f.surface {
            Surface::Cylinder {
                origin,
                axis,
                radius,
                convex: true,
            } => {
                let q = sub(p, origin);
                self.same(radius, self.thickness)
                    && length(sub(q, scale(axis, dot(q, axis)))) < 1e-2 * self.thickness
            }
            _ => false,
        })
    }

    /// The flat course of `side` on the laid face `face`.
    fn piece(&self, face: usize, side: Side) -> Piece {
        let edge = &self.solid.edges[side.edge];
        let mut points = edge.points();
        if !side.forward {
            points.reverse();
        }
        let flat: Vec<V2> = points.iter().map(|p| self.lay(face, *p)).collect();
        let ends = |flat: &[V2]| Piece::line(flat[0], flat[flat.len() - 1]);
        match (&edge.curve, self.laid[face]) {
            (Curve::Line, _) => ends(&flat),
            (Curve::Circle { center, axis, .. }, Some(Laid::Plane { .. })) => {
                let centre = self.lay(face, *center);
                let normal = self.solid.plane(face).expect("a flat face").1;
                if length(cross(normal, *axis)) < DIR_TOL {
                    let sweep: f64 = flat
                        .windows(2)
                        .map(|w| {
                            let (a, b) = (sub2(w[0], centre), sub2(w[1], centre));
                            cross2(a, b).atan2(dot2(a, b))
                        })
                        .sum();
                    return Piece {
                        points: flat,
                        arc: Some((centre, sweep)),
                    };
                }
                Piece {
                    points: flat,
                    arc: None,
                }
            }
            // An arc square to the axis lies straight across the bend.
            (Curve::Circle { axis, .. }, Some(Laid::Round(k)))
                if length(cross(self.rounds[k].axis, *axis)) < DIR_TOL =>
            {
                ends(&flat)
            }
            _ => Piece {
                points: flat,
                arc: None,
            },
        }
    }
}

/// The contour of a closed ring of pieces.
fn contour(pieces: &[Piece]) -> Contour {
    if let Some((centre, _)) = pieces[0].arc {
        let radius = dist2(pieces[0].first(), centre);
        let whole = pieces.iter().all(|p| {
            p.arc.is_some_and(|(c, _)| {
                dist2(c, centre) < TOL && (dist2(p.first(), c) - radius).abs() < TOL
            })
        });
        let turned: f64 = pieces.iter().filter_map(|p| p.arc).map(|(_, s)| s).sum();
        if whole && (turned.abs() - std::f64::consts::TAU).abs() < 1e-3 {
            return Contour::Circle {
                center: centre,
                radius,
            };
        }
    }
    let mut out: Vec<(V2, f64)> = Vec::new();
    for piece in pieces {
        match piece.arc {
            Some((centre, sweep)) => {
                // A bulge says less than a whole turn: at most a half in one.
                let parts = (sweep.abs() / std::f64::consts::PI - 1e-9).ceil().max(1.0) as usize;
                let r = sub2(piece.first(), centre);
                for k in 0..parts {
                    let (s, c) = (sweep * k as f64 / parts as f64).sin_cos();
                    let p = add2(centre, [r[0] * c - r[1] * s, r[0] * s + r[1] * c]);
                    out.push((p, (sweep / parts as f64 / 4.0).tan()));
                }
            }
            None => out.extend(
                piece.points[..piece.points.len() - 1]
                    .iter()
                    .map(|p| (*p, 0.0)),
            ),
        }
    }
    // Drop points the contour does not need: repeated ones, and those on a
    // straight run between two straight segments.
    let mut k = 0;
    while out.len() > 3 && k < out.len() {
        let n = out.len();
        let (prev, here, next) = (out[(k + n - 1) % n], out[k], out[(k + 1) % n]);
        let (a, b) = (sub2(here.0, prev.0), sub2(next.0, here.0));
        let (la, lb) = (dot2(a, a).sqrt(), dot2(b, b).sqrt());
        let repeated = lb < TOL / 10.0 && here.1 == 0.0;
        let straight = prev.1 == 0.0
            && here.1 == 0.0
            && cross2(a, b).abs() < 1e-7 * la * lb
            && dot2(a, b) > 0.0;
        if repeated || straight {
            out.remove(k);
            k = k.saturating_sub(1);
        } else {
            k += 1;
        }
    }
    Contour::Path(out)
}

/// Joins loose pieces end to start into closed rings.
fn rings(mut loose: Vec<Piece>) -> Result<Vec<Vec<Piece>>, String> {
    let mut out = Vec::new();
    while let Some(first) = loose.pop() {
        let mut ring = vec![first];
        loop {
            let end = ring[ring.len() - 1].last();
            if dist2(end, ring[0].first()) < 20.0 * TOL {
                break;
            }
            let near = loose
                .iter()
                .enumerate()
                .map(|(k, p)| (dist2(end, p.first()), k))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match near {
                Some((gap, k)) if gap < 20.0 * TOL => ring.push(loose.swap_remove(k)),
                _ => {
                    return Err(
                        "the blank's outline does not close: the part has a corner this \
                         command cannot lay flat"
                            .into(),
                    )
                }
            }
        }
        out.push(ring);
    }
    Ok(out)
}

/// Where the segment `a`-`b` runs inside the material of `edges`.
fn inside_parts(a: V2, b: V2, edges: &[(V2, V2)]) -> Vec<[V2; 2]> {
    let d = sub2(b, a);
    let l = dot2(d, d).sqrt();
    if l < TOL {
        return Vec::new();
    }
    let mut cuts: Vec<f64> = vec![0.0, 1.0];
    for (p, q) in edges {
        let e = sub2(*q, *p);
        let turn = cross2(d, e);
        if turn.abs() < 1e-12 * l {
            continue;
        }
        let s = cross2(sub2(*p, a), e) / turn;
        let t = cross2(sub2(*p, a), d) / turn;
        if (-1e-9..=1.0 + 1e-9).contains(&t) && s > 0.0 && s < 1.0 {
            cuts.push(s);
        }
    }
    cuts.sort_by(f64::total_cmp);
    let at = |s: f64| add2(a, scale2(d, s));
    let within = |p: V2| {
        edges.iter().fold(false, |odd, (u, v)| {
            let crosses = (u[1] > p[1]) != (v[1] > p[1])
                && p[0] < (v[0] - u[0]) * (p[1] - u[1]) / (v[1] - u[1]) + u[0];
            odd != crosses
        })
    };
    let mut out: Vec<[V2; 2]> = Vec::new();
    for w in cuts.windows(2) {
        if (w[1] - w[0]) * l < TOL || !within(at(0.5 * (w[0] + w[1]))) {
            continue;
        }
        match out.last_mut() {
            Some(last) if dist2(last[1], at(w[0])) < TOL => last[1] = at(w[1]),
            _ => out.push([at(w[0]), at(w[1])]),
        }
    }
    out
}

/// Bend lines run where the material is: they stop at holes and notches.
pub(crate) fn clip_lines(blank: &mut Blank) {
    let mut edges: Vec<(V2, V2)> = Vec::new();
    for c in std::iter::once(&blank.outer).chain(&blank.inner) {
        let ring = c.points();
        edges.extend((0..ring.len()).map(|k| (ring[k], ring[(k + 1) % ring.len()])));
    }
    for bend in &mut blank.bends {
        for lines in [&mut bend.lines, &mut bend.tangents] {
            *lines = lines
                .iter()
                .flat_map(|[a, b]| inside_parts(*a, *b, &edges))
                .collect();
        }
    }
}

/// Whether a ring runs across itself.
fn crosses_itself(ring: &[V2]) -> bool {
    let n = ring.len();
    let side = |a: V2, b: V2, p: V2| {
        let d = sub2(b, a);
        let s = cross2(d, sub2(p, a)) / dot2(d, d).sqrt().max(1e-12);
        if s.abs() < 1e-3 {
            0.0
        } else {
            s.signum()
        }
    };
    (0..n).any(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        (i + 2..n).any(|j| {
            if i == 0 && j == n - 1 {
                return false;
            }
            let (c, d) = (ring[j], ring[(j + 1) % n]);
            side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
        })
    })
}

/// The thickness of the sheet and its largest flat face.
fn sheet_of(solid: &Solid) -> Result<(f64, usize), String> {
    let base = (0..solid.faces.len())
        .filter(|f| solid.plane(*f).is_some())
        .max_by(|a, b| solid.plane_area(*a).total_cmp(&solid.plane_area(*b)))
        .ok_or("the solid has no flat face: rolled and drawn parts cannot be unfolded")?;
    let (thickness, _) = *solid
        .opposite(base)
        .first()
        .ok_or("the solid is not a sheet part: nothing lies behind its largest flat face")?;
    if solid.mean_width(base) < thickness {
        return Err(format!(
            "the solid is not a sheet part: it is {} mm thick, more than it is wide",
            short(thickness)
        ));
    }
    Ok((thickness, base))
}

/// The thickness the part is made of.
pub fn thickness(solid: &Solid) -> Result<f64, String> {
    sheet_of(solid).map(|(t, _)| t)
}

/// The box round the bent part, lying on its largest flat and turned the way
/// it takes the least room there.
fn finished(solid: &Solid, base: usize) -> V3 {
    let (_, normal) = solid.plane(base).expect("the base is flat");
    let points: Vec<V3> = solid.edges.iter().flat_map(|e| e.points()).collect();
    let extent = |d: V3| {
        let (low, high) = points.iter().fold((f64::MAX, f64::MIN), |(l, h), p| {
            let x = dot(*p, d);
            (l.min(x), h.max(x))
        });
        high - low
    };
    let sides = solid.faces[base].loops.iter().flatten();
    let [a, b] = sides
        .filter_map(|side| solid.straight(side.edge))
        .map(|u| [extent(u), extent(unit(cross(normal, u)))])
        .min_by(|p, q| (p[0] * p[1]).total_cmp(&(q[0] * q[1])))
        .unwrap_or_else(|| {
            let any = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
            let u = unit(cross(normal, any[usize::from(normal[0].abs() >= 0.8)]));
            [extent(u), extent(unit(cross(normal, u)))]
        });
    [a.max(b), a.min(b), extent(normal)]
}

/// The blank of `solid`. `radius` is the inside radius sharp corners are bent
/// with. The blank is seen from the side most bends go up on, or from the
/// other one with `flip`.
pub fn unfold(solid: &Solid, method: &Method, radius: f64, flip: bool) -> Result<Blank, String> {
    let (thickness, base) = sheet_of(solid)?;
    let back = solid.opposite(base)[0].1;
    let one = walk(solid, method, radius, thickness, base)?;
    let up = |b: &Blank| -> f64 {
        b.bends
            .iter()
            .map(|b| {
                if b.up {
                    b.fold.angle_deg
                } else {
                    -b.fold.angle_deg
                }
            })
            .sum()
    };
    if (up(&one) < 0.0) != flip {
        return walk(solid, method, radius, thickness, back);
    }
    Ok(one)
}

fn walk(
    solid: &Solid,
    method: &Method,
    radius: f64,
    thickness: f64,
    base: usize,
) -> Result<Blank, String> {
    let mut walk = Walk {
        solid,
        thickness,
        method,
        radius,
        laid: vec![None; solid.faces.len()],
        rounds: Vec::new(),
        sharps: Vec::new(),
        bends: Vec::new(),
    };
    // The base's longest straight edge lies level.
    let level = solid.faces[base]
        .loops
        .iter()
        .flatten()
        .filter_map(|side| {
            let e = &solid.edges[side.edge];
            Some((length(sub(e.end, e.start)), solid.straight(side.edge)?))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let (at, normal) = solid.plane(base).expect("the base is flat");
    let u = level.map_or_else(
        || {
            let any = if normal[0].abs() < 0.8 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            unit(cross(normal, any))
        },
        |(_, d)| d,
    );
    walk.lay_plane(base, at, u, [0.0, 0.0], [1.0, 0.0]);
    let mut queue = VecDeque::from([base]);
    while let Some(face) = queue.pop_front() {
        for side in solid.faces[face].loops.iter().flatten() {
            walk.cross(face, *side, &mut queue)?;
        }
    }

    let mut warnings = Vec::new();
    // A flange the walk did not come to would be missing from the blank.
    let mut known: HashSet<usize> = HashSet::new();
    for face in 0..solid.faces.len() {
        if walk.laid[face].is_some() && solid.plane(face).is_some() {
            known.insert(face);
            known.extend(
                solid
                    .opposite(face)
                    .into_iter()
                    .filter(|(deep, _)| walk.same(*deep, thickness))
                    .map(|(_, other)| other),
            );
        }
    }
    let missed = (0..solid.faces.len())
        .filter(|f| !known.contains(f))
        // The narrow faces between the skins are as wide as the sheet is thick.
        .filter(|&f| solid.plane(f).is_some() && solid.mean_width(f) > 1.2 * thickness)
        .count();
    if missed > 0 {
        return Err(format!(
            "{missed} flat face{} of the part cannot be reached over a bend from the largest one, \
             which is {} mm thick. The part has another thickness there, is welded from several \
             sheets, or has a bend that is not a plain cylinder",
            if missed == 1 { "" } else { "s" },
            short(thickness)
        ));
    }
    let count =
        |what: fn(&Surface) -> bool| solid.faces.iter().filter(|f| what(&f.surface)).count();
    if count(|s| *s == Surface::Cone) > 0 {
        warnings.push(
            "Countersinks or tapered holes: the blank shows them as wide as they are on the side \
             seen. Check the size to cut."
                .to_string(),
        );
    }
    if count(|s| *s == Surface::Formed) > 0 {
        warnings.push(
            "The part has formed or free-form surfaces (dimples, louvres, rounded edges). They \
             are not unfolded; only their outline on the sheet is cut."
                .to_string(),
        );
    }

    // The cut contours: every side of a laid face that does not run on into
    // another one.
    let fold_edges: HashSet<usize> = walk.sharps.iter().map(|s| s.edge).collect();
    let joined = |edge: usize| -> bool {
        let e = &solid.edges[edge];
        let [a, b] = e.faces[..] else { return false };
        walk.laid[a].is_some()
            && walk.laid[b].is_some()
            && [e.start, e.end]
                .iter()
                .all(|p| dist2(walk.lay(a, *p), walk.lay(b, *p)) < 10.0 * TOL)
    };
    let mut ripped = 0usize;
    let mut contours: Vec<Contour> = Vec::new();
    let mut loose: Vec<Piece> = Vec::new();
    // Where the outline stops at each end of a sharp corner's edge on a face,
    // in the order that face's loop runs.
    let mut stops: HashMap<(usize, usize), (V2, V2)> = HashMap::new();
    for face in 0..solid.faces.len() {
        if walk.laid[face].is_none() {
            continue;
        }
        for ring in &solid.faces[face].loops {
            let n = ring.len();
            let mut pieces: Vec<Option<Piece>> = Vec::with_capacity(n);
            for side in ring {
                let inner = fold_edges.contains(&side.edge) || joined(side.edge);
                let both_laid = solid
                    .across(side.edge, face)
                    .is_some_and(|other| walk.laid[other].is_some());
                ripped += usize::from(!inner && both_laid);
                pieces.push((!inner).then(|| walk.piece(face, *side)));
            }
            // The line each sharp corner's zone starts at: a point, the way
            // the loop runs along it and the way into the face.
            let zones: Vec<Option<(V2, V2, V2, f64)>> = ring
                .iter()
                .map(|side| {
                    let sharp = walk.sharps.iter().find(|s| s.edge == side.edge)?;
                    let e = &solid.edges[side.edge];
                    let (a, b) = if side.forward {
                        (e.start, e.end)
                    } else {
                        (e.end, e.start)
                    };
                    let (a, b) = (walk.lay(face, a), walk.lay(face, b));
                    let d = sub2(b, a);
                    let along = scale2(d, 1.0 / dot2(d, d).sqrt());
                    let into = left(along);
                    Some((
                        add2(a, scale2(into, sharp.setback)),
                        along,
                        into,
                        sharp.setback,
                    ))
                })
                .collect();
            for k in 0..n {
                let Some((at, along, into, setback)) = zones[k] else {
                    continue;
                };
                let edge = &solid.edges[ring[k].edge];
                let long = length(sub(edge.end, edge.start));
                let mut ends = [at, add2(at, scale2(along, long))];
                for (which, beside) in [(0, (k + n - 1) % n), (1, (k + 1) % n)] {
                    if let Some((other, direction, ..)) = zones[beside] {
                        // Two corners meet: both zones are taken off.
                        let turn = cross2(along, direction);
                        if turn.abs() > DIR_TOL {
                            let s = cross2(sub2(other, at), direction) / turn;
                            ends[which] = add2(at, scale2(along, s));
                        }
                    } else if let Some(piece) = &mut pieces[beside] {
                        let last = piece.points.len() - 1;
                        let (end, next) = if which == 0 { (last, last - 1) } else { (0, 1) };
                        let run = sub2(piece.points[next], piece.points[end]);
                        let deep = dot2(run, into);
                        // Along a straight side as far as the zone reaches.
                        if piece.arc.is_none() && deep > setback {
                            ends[which] = add2(piece.points[end], scale2(run, setback / deep));
                        }
                        piece.points[end] = ends[which];
                        piece.arc = None;
                    }
                }
                stops.insert((face, ring[k].edge), (ends[0], ends[1]));
            }
            let whole = pieces.iter().all(Option::is_some);
            let mut pieces: Vec<Piece> = pieces.into_iter().flatten().collect();
            if pieces.is_empty() {
                continue;
            }
            if whole {
                contours.push(contour(&pieces));
            } else {
                loose.append(&mut pieces);
            }
        }
    }
    // Across a sharp corner's zone the outline runs straight from one
    // flange to the other.
    for sharp in &walk.sharps {
        let (a, b) = (stops[&(sharp.a, sharp.edge)], stops[&(sharp.b, sharp.edge)]);
        loose.push(Piece::line(a.0, b.1));
        loose.push(Piece::line(b.0, a.1));
    }
    for ring in rings(loose)? {
        contours.push(contour(&ring));
    }
    if ripped > 0 {
        warnings.push(
            "The part closes on itself, so the blank is opened along an edge or its corners. \
             Check where the seams are and leave the gap your corners need."
                .to_string(),
        );
    }

    // The outer contour goes counter-clockwise, cut-outs clockwise.
    let mut outer = None;
    let mut inner = Vec::new();
    let mut total = 0.0;
    let largest = contours
        .iter()
        .enumerate()
        .max_by(|a, b| {
            area(&a.1.points())
                .abs()
                .total_cmp(&area(&b.1.points()).abs())
        })
        .map(|(k, _)| k);
    for (k, c) in contours.into_iter().enumerate() {
        let size = match &c {
            Contour::Circle { radius, .. } => std::f64::consts::PI * radius * radius,
            c => area(&c.points()).abs(),
        };
        if Some(k) == largest {
            total += size;
            outer = Some(c);
        } else {
            total -= size;
            inner.push(c);
        }
    }
    let mut outer = outer.ok_or("the part has no outline")?;
    let ring = outer.points();
    if crosses_itself(&ring) {
        return Err(
            "the flanges overlap when laid flat: this part cannot be cut from one piece".into(),
        );
    }

    let mut bends = walk.bends;
    let sharp = bends.iter().filter(|b| b.sharp).count();
    if sharp > 0 {
        warnings.push(format!(
            "{sharp} bend{} modelled as sharp corner{}: worked out with the inside radius of {} mm.",
            if sharp == 1 { " is" } else { "s are" },
            if sharp == 1 { "" } else { "s" },
            short(radius)
        ));
    }

    // The lower left corner of the box goes to the origin.
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &ring {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let by = scale2(lo, -1.0);
    outer.moved(by);
    inner.iter_mut().for_each(|c| c.moved(by));
    for bend in &mut bends {
        for line in bend.lines.iter_mut().chain(&mut bend.tangents) {
            *line = line.map(|p| add2(p, by));
        }
    }
    let mut blank = Blank {
        thickness,
        outer,
        inner,
        bends,
        size: sub2(hi, lo),
        area: total,
        finished: finished(solid, base),
        warnings,
    };
    clip_lines(&mut blank);
    Ok(blank)
}

#[cfg(test)]
#[path = "unfold_tests.rs"]
mod tests;

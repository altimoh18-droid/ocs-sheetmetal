// SPDX-License-Identifier: GPL-3.0-only
//! The flat pattern of a press-brake part from its side profile.
//!
//! The profile is a 2D polyline seen along the bend lines: straight segments
//! are the flanges, and each bend is either a sharp corner (the shop's inside
//! radius is used) or an arc tangent to both flanges (its own radius is
//! used). The user says which surface the polyline and its dimensions follow
//! (inside, outside or the middle of the sheet); a sharp corner's flanges
//! then lose that surface's setback, and every bend adds its bend allowance.

use crate::bend::{fold, Fold, Method};
use crate::table::short;

/// Which surface of the sheet the profile's lines follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reference {
    /// Outside dimensions (to the outside mould lines), as most part drawings
    /// are dimensioned.
    #[default]
    Outside,
    /// Inside dimensions.
    Inside,
    /// The middle of the sheet.
    Centre,
}

impl Reference {
    pub const ALL: [Reference; 3] = [Reference::Outside, Reference::Inside, Reference::Centre];

    pub fn label(self) -> &'static str {
        match self {
            Reference::Outside => "Outside of the sheet (outside dimensions)",
            Reference::Inside => "Inside of the sheet (inside dimensions)",
            Reference::Centre => "Middle of the sheet (centre line)",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Reference::Outside => "outside",
            Reference::Inside => "inside",
            Reference::Centre => "centre",
        }
    }

    pub fn from_key(key: &str) -> Option<Reference> {
        Reference::ALL.into_iter().find(|r| r.key() == key)
    }

    /// How far the surface lies from the inside of a bend.
    fn offset(self, thickness: f64) -> f64 {
        match self {
            Reference::Outside => thickness,
            Reference::Inside => 0.0,
            Reference::Centre => thickness / 2.0,
        }
    }
}

/// One vertex of a 2D polyline; `bulge` shapes the segment to the next
/// vertex (`tan(sweep / 4)`, positive counter-clockwise, 0 for a line).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub x: f64,
    pub y: f64,
    pub bulge: f64,
}

impl Vertex {
    pub fn line(x: f64, y: f64) -> Vertex {
        Vertex { x, y, bulge: 0.0 }
    }
}

/// What the sheet is.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub thickness: f64,
    /// Inside radius of the sharp corners.
    pub radius: f64,
    pub method: Method,
    pub reference: Reference,
}

/// A bend of the flat pattern.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatBend {
    /// 1, 2, ... from the profile's start.
    pub number: usize,
    /// Where the bend zone starts, its centre line and its end, measured from
    /// the start of the blank.
    pub start: f64,
    pub centre: f64,
    pub end: f64,
    /// `true` when the profile turns left (counter-clockwise) at this bend
    /// as it is walked from its start.
    pub up: bool,
    pub fold: Fold,
}

/// The flat pattern of a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatPattern {
    /// The developed length of the blank.
    pub length: f64,
    /// The flat length of each flange, in order.
    pub flanges: Vec<f64>,
    /// The legs of the bent part, in order, measured to its outside.
    pub finished: Vec<f64>,
    pub bends: Vec<FlatBend>,
}

impl FlatPattern {
    /// The bent part's sizes in words; `None` for a part without bends.
    pub fn finished_text(&self, width: f64, times: &str) -> Option<String> {
        let legs: Vec<String> = self.finished.iter().map(|l| short(*l)).collect();
        (!self.bends.is_empty()).then(|| {
            format!(
                "{} mm outside, {} mm wide",
                legs.join(&format!(" {times} ")),
                short(width)
            )
        })
    }

    /// The bend schedule as lines of text for the command line.
    pub fn schedule(&self) -> Vec<String> {
        let mut out = Vec::new();
        for bend in &self.bends {
            let f = &bend.fold;
            out.push(format!(
                "  Bend {}: {} {}°  R{}  at {} mm  (BA {}{})",
                bend.number,
                if bend.up { "UP" } else { "DOWN" },
                short(f.angle_deg),
                short(f.radius),
                short(bend.centre),
                short(f.allowance),
                f.deduction
                    .map(|d| format!(", BD {}", short(d)))
                    .unwrap_or_default()
            ));
        }
        out
    }
}

#[derive(Debug, Clone, Copy)]
enum Element {
    Line {
        length: f64,
        dir: [f64; 2],
        /// Index of the polyline vertex it starts at.
        from: usize,
    },
    Arc {
        radius: f64,
        /// Signed sweep, radians (positive counter-clockwise).
        sweep: f64,
        start_dir: [f64; 2],
        end_dir: [f64; 2],
        from: usize,
    },
}

impl Element {
    fn start_dir(&self) -> [f64; 2] {
        match self {
            Element::Line { dir, .. } => *dir,
            Element::Arc { start_dir, .. } => *start_dir,
        }
    }
    fn end_dir(&self) -> [f64; 2] {
        match self {
            Element::Line { dir, .. } => *dir,
            Element::Arc { end_dir, .. } => *end_dir,
        }
    }
    fn from(&self) -> usize {
        match self {
            Element::Line { from, .. } | Element::Arc { from, .. } => *from,
        }
    }
}

fn rotate(v: [f64; 2], angle: f64) -> [f64; 2] {
    let (s, c) = angle.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

/// The signed turn from direction `a` to direction `b`, radians.
fn turn(a: [f64; 2], b: [f64; 2]) -> f64 {
    let cross = a[0] * b[1] - a[1] * b[0];
    let dot = a[0] * b[0] + a[1] * b[1];
    cross.atan2(dot)
}

const LENGTH_EPS: f64 = 1e-9;
/// Turns below this are a straight run, degrees.
const STRAIGHT_DEG: f64 = 0.01;
/// A flange may come out this much shorter than zero from rounding, mm.
const FLANGE_EPS: f64 = 1e-6;

fn elements(vertices: &[Vertex]) -> Vec<Element> {
    let mut out = Vec::new();
    for i in 0..vertices.len().saturating_sub(1) {
        let (a, b) = (vertices[i], vertices[i + 1]);
        let chord = [b.x - a.x, b.y - a.y];
        let c = (chord[0] * chord[0] + chord[1] * chord[1]).sqrt();
        if c < LENGTH_EPS {
            continue;
        }
        let dir = [chord[0] / c, chord[1] / c];
        if a.bulge.abs() < 1e-9 {
            out.push(Element::Line {
                length: c,
                dir,
                from: i,
            });
        } else {
            let sweep = 4.0 * a.bulge.atan();
            let radius = c / (2.0 * (sweep.abs() / 2.0).sin());
            out.push(Element::Arc {
                radius,
                sweep,
                start_dir: rotate(dir, -sweep / 2.0),
                end_dir: rotate(dir, sweep / 2.0),
                from: i,
            });
        }
    }
    // Merge straight runs: a line followed by a line in the same direction.
    let mut merged: Vec<Element> = Vec::new();
    for e in out {
        if let (
            Some(Element::Line {
                length: prev,
                dir: pd,
                ..
            }),
            Element::Line { length, dir, .. },
        ) = (merged.last_mut(), &e)
        {
            if turn(*pd, *dir).to_degrees().abs() < STRAIGHT_DEG {
                *prev += *length;
                continue;
            }
        }
        merged.push(e);
    }
    merged
}

/// The flat pattern of an open profile.
pub fn develop(vertices: &[Vertex], closed: bool, sheet: &Sheet) -> Result<FlatPattern, String> {
    if closed {
        return Err(
            "the profile is closed: a blank needs a seam. Open the polyline where the \
                    seam goes (BREAK) and run the command again"
                .into(),
        );
    }
    let elements = elements(vertices);
    if elements.is_empty() {
        return Err("the profile has no length".into());
    }
    let t = sheet.thickness;
    let offset = sheet.reference.offset(t);
    // A vertex number as the user sees it in the Properties panel (1-based).
    let vertex = |i: usize| i + 1;

    // Pieces in order: flanges (lines) and bends (arcs and sharp corners).
    enum Piece {
        Flange { length: f64, from: usize },
        Bend { fold: Fold, up: bool },
    }
    let mut pieces: Vec<Piece> = Vec::new();
    // The setback a sharp corner takes off the flange before it.
    let mut pending_setback = 0.0;
    for (n, e) in elements.iter().enumerate() {
        // The corner between the element before and this one.
        if n > 0 {
            let prev = elements[n - 1];
            let kink = turn(prev.end_dir(), e.start_dir()).to_degrees();
            if kink.abs() >= STRAIGHT_DEG {
                let at = vertex(e.from());
                match (prev, e) {
                    (Element::Line { .. }, Element::Line { .. }) => {
                        if kink.abs() >= 180.0 - 1e-6 {
                            return Err(format!(
                                "the profile doubles back on itself at vertex {at}: draw a hem \
                                 as an arc"
                            ));
                        }
                        let f = fold(&sheet.method, t, sheet.radius, kink.abs())?;
                        let setback =
                            (sheet.radius + offset) * (kink.abs().to_radians() / 2.0).tan();
                        // Take the setback off the flange before.
                        if let Some(Piece::Flange { length, .. }) = pieces.last_mut() {
                            *length -= setback;
                        }
                        pieces.push(Piece::Bend {
                            fold: f,
                            up: kink > 0.0,
                        });
                        pending_setback = setback;
                    }
                    _ => {
                        return Err(format!(
                            "the arc at vertex {at} meets the segment beside it at a corner of \
                             {}°: an arc stands for a bend and must be tangent to the flanges \
                             on both sides (FILLET draws it so)",
                            short(kink.abs())
                        ));
                    }
                }
            }
        }
        match *e {
            Element::Line { length, from, .. } => {
                pieces.push(Piece::Flange {
                    length: length - pending_setback,
                    from,
                });
                pending_setback = 0.0;
            }
            Element::Arc {
                radius,
                sweep,
                from,
                ..
            } => {
                let inside = radius - offset;
                if inside < -1e-6 {
                    return Err(format!(
                        "the arc at vertex {} has a radius of {} mm, smaller than the sheet \
                         thickness allows for the {} the profile follows",
                        vertex(from),
                        short(radius),
                        match sheet.reference {
                            Reference::Outside => "outside",
                            Reference::Inside => "inside",
                            Reference::Centre => "middle",
                        }
                    ));
                }
                let f = fold(&sheet.method, t, inside.max(0.0), sweep.abs().to_degrees())?;
                pieces.push(Piece::Bend {
                    fold: f,
                    up: sweep > 0.0,
                });
                pending_setback = 0.0;
            }
        }
    }

    let mut x = 0.0;
    let mut flanges = Vec::new();
    let mut bends = Vec::new();
    let flange_count = pieces
        .iter()
        .filter(|p| matches!(p, Piece::Flange { .. }))
        .count();
    let mut finished = Vec::new();
    // What a bend adds to the leg beside it, to the outside of the part.
    let beyond = |piece: Option<&Piece>| match piece {
        Some(Piece::Bend { fold, .. }) => fold.outside_setback.unwrap_or(fold.radius + t),
        _ => 0.0,
    };
    for (n, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Flange { length, from } => {
                if *length < -FLANGE_EPS {
                    let n = flanges.len() + 1;
                    return Err(format!(
                        "flange {n} of {flange_count} (from vertex {}) is too short for its \
                         bends: their setbacks take {} mm more than it has. Lengthen it or use \
                         a smaller radius",
                        vertex(*from),
                        short(-length)
                    ));
                }
                let length = length.max(0.0);
                flanges.push(length);
                let before = n.checked_sub(1).and_then(|n| pieces.get(n));
                finished.push(length + beyond(before) + beyond(pieces.get(n + 1)));
                x += length;
            }
            Piece::Bend { fold, up } => {
                let start = x;
                x += fold.allowance;
                bends.push(FlatBend {
                    number: bends.len() + 1,
                    start,
                    centre: start + fold.allowance / 2.0,
                    end: x,
                    up: *up,
                    fold: *fold,
                });
            }
        }
    }
    Ok(FlatPattern {
        length: x,
        flanges,
        finished,
        bends,
    })
}

/// A profile from leg lengths and the signed bend angle after each leg
/// (positive turns left), starting at the origin along +X. For the AI tool
/// and the tests.
pub fn profile_from_legs(legs: &[f64], angles_deg: &[f64]) -> Result<Vec<Vertex>, String> {
    if legs.is_empty() {
        return Err("give at least one leg".into());
    }
    if angles_deg.len() + 1 != legs.len() {
        return Err(format!(
            "{} legs need {} bend angles, one between each pair; {} were given",
            legs.len(),
            legs.len() - 1,
            angles_deg.len()
        ));
    }
    let mut dir = [1.0, 0.0];
    let mut at = [0.0, 0.0];
    let mut out = vec![Vertex::line(0.0, 0.0)];
    for (i, leg) in legs.iter().enumerate() {
        if !(leg.is_finite() && *leg > 0.0) {
            return Err(format!("leg {} must be longer than 0 mm", i + 1));
        }
        at = [at[0] + dir[0] * leg, at[1] + dir[1] * leg];
        out.push(Vertex::line(at[0], at[1]));
        if let Some(angle) = angles_deg.get(i) {
            dir = rotate(dir, angle.to_radians());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn sheet(reference: Reference) -> Sheet {
        Sheet {
            thickness: 2.0,
            radius: 2.0,
            method: Method::KFactor(0.33),
            reference,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_channel_by_outside_dimensions() {
        // 50 x 100 x 50 outside, t2 R2 K0.33.
        let p = profile_from_legs(&[50.0, 100.0, 50.0], &[90.0, 90.0]).unwrap();
        let flat = develop(&p, false, &sheet(Reference::Outside)).unwrap();
        let ba = FRAC_PI_2 * 2.66;
        assert!(
            close(flat.length, 46.0 + 92.0 + 46.0 + 2.0 * ba),
            "{}",
            flat.length
        );
        // The same as the deduction rule: sum of legs less a deduction per bend.
        let bd = flat.bends[0].fold.deduction.unwrap();
        assert!(close(flat.length, 200.0 - 2.0 * bd));
        assert_eq!(flat.flanges.len(), 3);
        assert!(flat.bends.iter().all(|b| b.up));
        assert!(close(flat.bends[0].centre, 46.0 + ba / 2.0));
    }

    #[test]
    fn inside_and_centre_dimensions() {
        let p = profile_from_legs(&[50.0, 100.0], &[-90.0]).unwrap();
        let inside = develop(&p, false, &sheet(Reference::Inside)).unwrap();
        assert!(close(inside.length, 48.0 + 98.0 + FRAC_PI_2 * 2.66));
        assert!(!inside.bends[0].up);
        let centre = develop(&p, false, &sheet(Reference::Centre)).unwrap();
        assert!(close(centre.length, 47.0 + 97.0 + FRAC_PI_2 * 2.66));
    }

    #[test]
    fn an_arc_is_a_bend_with_its_own_radius() {
        // L shape with a filleted outside corner of R4 (outside), so inside R2.
        let b = (std::f64::consts::PI / 8.0).tan(); // 90° CCW
        let p = vec![
            Vertex::line(0.0, 0.0),
            Vertex {
                x: 46.0,
                y: 0.0,
                bulge: b,
            },
            Vertex::line(50.0, 4.0),
            Vertex::line(50.0, 50.0),
        ];
        let flat = develop(&p, false, &sheet(Reference::Outside)).unwrap();
        assert_eq!(flat.bends.len(), 1);
        assert!(close(flat.bends[0].fold.radius, 2.0));
        assert!(close(flat.length, 46.0 + 46.0 + FRAC_PI_2 * 2.66));
        // The same part drawn with a sharp corner gives the same blank.
        let sharp = profile_from_legs(&[50.0, 50.0], &[90.0]).unwrap();
        let flat2 = develop(&sharp, false, &sheet(Reference::Outside)).unwrap();
        assert!(close(flat.length, flat2.length));
    }

    #[test]
    fn straight_runs_split_into_segments_are_one_flange() {
        let p = vec![
            Vertex::line(0.0, 0.0),
            Vertex::line(20.0, 0.0),
            Vertex::line(50.0, 0.0),
            Vertex::line(50.0, 30.0),
        ];
        let flat = develop(&p, false, &sheet(Reference::Inside)).unwrap();
        assert_eq!(flat.flanges.len(), 2);
    }

    #[test]
    fn problems_are_explained() {
        let p = profile_from_legs(&[3.0, 50.0], &[90.0]).unwrap();
        let err = develop(&p, false, &sheet(Reference::Outside)).unwrap_err();
        assert!(
            err.contains("flange 1 of 2") && err.contains("too short"),
            "{err}"
        );
        let closed = develop(&p, true, &sheet(Reference::Outside)).unwrap_err();
        assert!(closed.contains("closed"));
        let kinked = vec![
            Vertex {
                x: 0.0,
                y: 0.0,
                bulge: 0.3,
            },
            Vertex::line(10.0, 0.0),
            Vertex::line(10.0, 20.0),
        ];
        assert!(develop(&kinked, false, &sheet(Reference::Outside))
            .unwrap_err()
            .contains("tangent"));
    }

    #[test]
    fn an_obtuse_bend_and_a_z_profile() {
        // Z: up then down, 135° bends (45° included would be 135 bent).
        let p = profile_from_legs(&[40.0, 30.0, 40.0], &[135.0, -135.0]).unwrap();
        let flat = develop(&p, false, &sheet(Reference::Outside)).unwrap();
        assert!(flat.bends[0].up && !flat.bends[1].up);
        let f = fold(&Method::KFactor(0.33), 2.0, 2.0, 135.0).unwrap();
        let ossb = f.outside_setback.unwrap();
        assert!(close(flat.length, 110.0 - 4.0 * ossb + 2.0 * f.allowance));
    }

    #[test]
    fn the_finished_legs_are_the_outside_sizes() {
        let legs = |reference, given: &[f64], angles: &[f64]| {
            let p = profile_from_legs(given, angles).unwrap();
            develop(&p, false, &sheet(reference)).unwrap().finished
        };
        let near = |a: Vec<f64>, b: &[f64]| {
            assert!(
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9),
                "{a:?}"
            );
        };
        let t = sheet(Reference::Inside).thickness;
        near(
            legs(Reference::Outside, &[50.0, 100.0, 50.0], &[90.0, 90.0]),
            &[50.0, 100.0, 50.0],
        );
        near(
            legs(Reference::Outside, &[40.0, 80.0, 30.0], &[90.0, -90.0]),
            &[40.0, 80.0, 30.0],
        );
        near(
            legs(Reference::Inside, &[50.0, 100.0, 50.0], &[90.0, 90.0]),
            &[50.0 + t, 100.0 + 2.0 * t, 50.0 + t],
        );
    }

    /// Cut, bent and measured at SSART Metal Industry, Ajman, December 2026.
    /// A change that moves these figures makes wrong blanks.
    #[test]
    fn the_factory_checked_channel_keeps_its_blank() {
        let sheet = Sheet {
            thickness: 2.0,
            radius: 2.0,
            method: Method::din6935(),
            reference: Reference::Outside,
        };
        let p = profile_from_legs(&[15.0, 50.0, 15.0], &[90.0, 90.0]).unwrap();
        let flat = develop(&p, false, &sheet).unwrap();
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.005, "{a} for {b}");
        near(flat.length, 72.326);
        near(flat.bends[0].centre, 13.08);
        near(flat.bends[1].centre - flat.bends[0].centre, 46.16);
        near(flat.length - flat.bends[1].centre, 13.08);
        near(flat.finished[0], 15.0);
        near(flat.finished[1], 50.0);
        near(flat.finished[2], 15.0);
    }
}

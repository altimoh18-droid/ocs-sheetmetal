// SPDX-License-Identifier: GPL-3.0-only
//! A solid's faces and edges as the host reads them (`solid.boundary@1`,
//! plugin API v82), put together from its pages.

use ocs_plugin_api::host::{Handle, HostApi};
use ocs_plugin_api::ops::{OpItemOutcome, OpRequest, ReadGrant};

/// The operation that reads a solid, in Open CAD Studio from plugin API 82
/// on. The plugin is built for API 81, whose hosts refuse it by name, so the
/// other commands work there too.
const OP_SOLID_BOUNDARY: &str = "solid.boundary@1";
const TOO_OLD: &str = "this Open CAD Studio cannot read a 3D solid's faces for a plugin yet: \
                       SM_UNFOLD needs a version newer than 2026.52. SM_FLAT makes the same \
                       blank from the part's side profile";
use serde_json::Value;

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 {
        scale(a, 1.0 / l)
    } else {
        a
    }
}

/// The host's words for not running a request at all.
fn refused(why: String) -> String {
    if why.contains("does not serve") || why.contains("not implemented by this host") {
        TOO_OLD.into()
    } else {
        why
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Surface {
    Plane {
        origin: V3,
        /// Out of the material.
        normal: V3,
    },
    Cylinder {
        origin: V3,
        axis: V3,
        radius: f64,
        /// The material lies on the axis' side.
        convex: bool,
    },
    Cone,
    /// A sphere, a torus or a free-form surface.
    Formed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    Line,
    Circle {
        center: V3,
        axis: V3,
        radius: f64,
        mid: V3,
    },
    Ellipse {
        center: V3,
        major: V3,
        minor: V3,
        mid: V3,
    },
    Points(Vec<V3>),
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub curve: Curve,
    pub start: V3,
    pub end: V3,
    /// The faces it bounds, each once per use.
    pub faces: Vec<usize>,
}

/// One edge of a loop, and whether the loop runs from its start to its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side {
    pub edge: usize,
    pub forward: bool,
}

#[derive(Debug, Clone)]
pub struct Face {
    pub surface: Surface,
    /// Seen from outside the material the face lies on the left of each loop.
    pub loops: Vec<Vec<Side>>,
}

#[derive(Debug, Clone, Default)]
pub struct Solid {
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
}

/// How many pieces a whole turn of a curve is sampled in.
const TURN_STEPS: f64 = 72.0;

impl Edge {
    /// Points along the edge from start to end, both included.
    pub fn points(&self) -> Vec<V3> {
        let on_turn = |center: V3, x: V3, y: V3, mid: V3| {
            let (xx, yy) = (dot(x, x), dot(y, y));
            let at = |p: V3| {
                let q = sub(p, center);
                (dot(q, y) / yy).atan2(dot(q, x) / xx)
            };
            let turn = std::f64::consts::TAU;
            let from = at(self.start);
            let ccw = |p: V3| (at(p) - from).rem_euclid(turn);
            let closed = length(sub(self.start, self.end)) < 1e-9 * (1.0 + xx.sqrt());
            let to_end = if closed { turn } else { ccw(self.end) };
            // The middle point says which way round the edge goes.
            let sweep = if ccw(mid) <= to_end {
                to_end
            } else {
                to_end - turn
            };
            let steps = ((sweep.abs() / turn * TURN_STEPS).ceil() as usize).max(2);
            let mut out: Vec<V3> = (0..=steps)
                .map(|k| {
                    let (s, c) = (from + sweep * k as f64 / steps as f64).sin_cos();
                    add(center, add(scale(x, c), scale(y, s)))
                })
                .collect();
            out[0] = self.start;
            out[steps] = self.end;
            out
        };
        match &self.curve {
            Curve::Line => vec![self.start, self.end],
            Curve::Circle {
                center, axis, mid, ..
            } => {
                let x = sub(self.start, *center);
                on_turn(*center, x, cross(*axis, x), *mid)
            }
            Curve::Ellipse {
                center,
                major,
                minor,
                mid,
            } => on_turn(*center, *major, *minor, *mid),
            Curve::Points(points) => points.clone(),
        }
    }
}

fn vec3(v: &Value) -> Option<V3> {
    let a = v.as_array().filter(|a| a.len() == 3)?;
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

fn surface(v: &Value) -> Option<Surface> {
    Some(match v["kind"].as_str()? {
        "plane" => Surface::Plane {
            origin: vec3(&v["origin"])?,
            normal: vec3(&v["normal"])?,
        },
        "cylinder" => Surface::Cylinder {
            origin: vec3(&v["origin"])?,
            axis: unit(vec3(&v["axis"])?),
            radius: v["radius"].as_f64()?,
            convex: v["convex"].as_bool()?,
        },
        // The kernel names some rounds a cone that does not taper.
        "cone" if v["half_angle"].as_f64()?.abs() < 1e-7 => Surface::Cylinder {
            origin: vec3(&v["origin"])?,
            axis: unit(vec3(&v["axis"])?),
            radius: v["radius"].as_f64()?,
            convex: v["convex"].as_bool()?,
        },
        "cone" => Surface::Cone,
        _ => Surface::Formed,
    })
}

fn curve(v: &Value) -> Option<Curve> {
    Some(match v["kind"].as_str()? {
        "line" => Curve::Line,
        "circle" => Curve::Circle {
            center: vec3(&v["center"])?,
            axis: unit(vec3(&v["axis"])?),
            radius: v["radius"].as_f64()?,
            mid: vec3(&v["mid"])?,
        },
        "ellipse" => Curve::Ellipse {
            center: vec3(&v["center"])?,
            major: vec3(&v["major"])?,
            minor: vec3(&v["minor"])?,
            mid: vec3(&v["mid"])?,
        },
        _ => Curve::Points(
            v["points"]
                .as_array()?
                .iter()
                .map(vec3)
                .collect::<Option<_>>()?,
        ),
    })
}

impl Solid {
    /// The solid from the rows of its faces and of its edges.
    pub fn from_rows(face_rows: &[Value], edge_rows: &[Value]) -> Option<Solid> {
        let mut faces = Vec::with_capacity(face_rows.len());
        for row in face_rows {
            let loops = row["loops"].as_array()?;
            let blank = Side {
                edge: usize::MAX,
                forward: true,
            };
            faces.push(Face {
                surface: surface(&row["surface"])?,
                loops: loops
                    .iter()
                    .map(|n| Some(vec![blank; n.as_u64()? as usize]))
                    .collect::<Option<_>>()?,
            });
        }
        let mut edges = Vec::with_capacity(edge_rows.len());
        for (edge, row) in edge_rows.iter().enumerate() {
            let mut used = Vec::new();
            for at in row["uses"].as_array()? {
                let index = |key: &str| at[key].as_u64().map(|n| n as usize);
                let face = index("face")?;
                *faces
                    .get_mut(face)?
                    .loops
                    .get_mut(index("loop")?)?
                    .get_mut(index("position")?)? = Side {
                    edge,
                    forward: at["forward"].as_bool()?,
                };
                used.push(face);
            }
            edges.push(Edge {
                curve: curve(&row["curve"])?,
                start: vec3(&row["start"])?,
                end: vec3(&row["end"])?,
                faces: used,
            });
        }
        let whole = faces
            .iter()
            .flat_map(|f| f.loops.iter().flatten())
            .all(|s| s.edge != usize::MAX);
        whole.then_some(Solid { faces, edges })
    }

    /// Reads the solid `handle` through the host, page by page.
    pub fn read(host: &mut dyn HostApi, handle: Handle) -> Result<Solid, String> {
        let mut grant: Option<ReadGrant> = None;
        let mut rev: Option<u64> = None;
        let mut pages = |collection: &str| -> Result<Vec<Value>, String> {
            let (mut rows, mut first) = (Vec::new(), 0u64);
            loop {
                let mut args = serde_json::json!({
                    "handle": format!("{:X}", handle.value()),
                    "collection": collection,
                    "range": { "first": first },
                });
                if let Some(rev) = rev {
                    args["expected_rev"] = rev.into();
                }
                let request = OpRequest::new(1, OP_SOLID_BOUNDARY, 1, args.to_string());
                let answer = host
                    .read_with_grant(&mut grant, &request)
                    .map_err(refused)?;
                if let Some(refusal) = answer.first_refusal() {
                    return Err(match refusal.code.as_str() {
                        "NotASolid" => "pick a 3D solid: the picked object is not one".into(),
                        _ => refusal.text(),
                    });
                }
                let page: Value = match answer.results.first().map(|r| &r.outcome) {
                    Some(OpItemOutcome::Applied { summary_json }) => {
                        serde_json::from_str(summary_json).map_err(|e| e.to_string())?
                    }
                    _ => return Err("Open CAD Studio gave no answer about the solid".into()),
                };
                rev = page["rev"].as_u64();
                rows.extend(page["rows"].as_array().cloned().unwrap_or_default());
                match page["next"].as_u64() {
                    Some(next) if next > first => first = next,
                    _ => return Ok(rows),
                }
            }
        };
        let faces = pages("faces")?;
        let edges = pages("edges")?;
        Solid::from_rows(&faces, &edges)
            .ok_or_else(|| "the solid's faces could not be read whole".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plugin is built with the API of Open CAD Studio 2026.52, which
    /// refuses the operation the way that version does.
    #[test]
    fn an_older_host_is_named_as_the_reason() {
        let request = OpRequest::new(1, OP_SOLID_BOUNDARY, 1, "{}".to_string());
        let why = ocs_plugin_api::ops::invoke_builtin(&request).unwrap_err();
        assert_eq!(refused(why), TOO_OLD);
        assert_eq!(refused("busy".into()), "busy");
    }
}

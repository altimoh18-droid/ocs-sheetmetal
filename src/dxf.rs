// SPDX-License-Identifier: GPL-3.0-only
//! Flat blanks as DXF files for the laser: only what is cut and, if wanted,
//! the bend lines, each blank with its lower left corner at the origin, in
//! millimetres. Dimensions, notes and the 3D part stay in the drawing.

use std::path::Path;

use ocs_plugin_api::host::acadrust::entities::{Circle, LwPolyline};
use ocs_plugin_api::host::acadrust::tables::Layer;
use ocs_plugin_api::host::acadrust::types::DxfVersion;
use ocs_plugin_api::host::acadrust::{Document, DxfWriter, Vector2, Vector3};
use ocs_plugin_api::host::{EntityType, Handle};

use crate::draw::{self, BEND_DOWN, BEND_NOTES, BEND_UP, CUT_INNER, CUT_OUTER};
use crate::table::short;
use crate::unfold::{area, Contour, V2};

/// A blank found in the drawing.
#[derive(Debug, Clone)]
pub struct FlatBlank {
    /// Handle of its outline.
    pub outline: Handle,
    /// Its outline, holes and bend lines.
    pub cut: Vec<EntityType>,
    pub bends: Vec<EntityType>,
    /// Lower left corner and size.
    pub corner: V2,
    pub size: V2,
    /// The thickness its title note gives.
    pub thickness: Option<String>,
}

/// Whether a layer holds something of a blank.
pub fn is_blank_layer(layer: &str) -> bool {
    [CUT_OUTER, CUT_INNER, BEND_UP, BEND_DOWN, BEND_NOTES]
        .iter()
        .any(|l| l.eq_ignore_ascii_case(layer))
}

/// A closed curve as a contour.
fn contour(entity: &EntityType) -> Option<Contour> {
    match entity {
        EntityType::LwPolyline(p) if p.is_closed && p.vertices.len() > 1 => {
            let side = if p.normal.z < 0.0 { -1.0 } else { 1.0 };
            Some(Contour::Path(
                p.vertices
                    .iter()
                    .map(|v| ([side * v.location.x, v.location.y], side * v.bulge))
                    .collect(),
            ))
        }
        EntityType::Circle(c) => {
            let side = if c.normal.z < 0.0 { -1.0 } else { 1.0 };
            Some(Contour::Circle {
                center: [side * c.center.x, c.center.y],
                radius: c.radius,
            })
        }
        _ => None,
    }
}

fn bounds(points: &[V2]) -> (V2, V2) {
    points.iter().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        },
    )
}

/// The exact box of a contour.
fn contour_box(c: &Contour) -> (V2, V2) {
    match c {
        Contour::Circle {
            center: [x, y],
            radius: r,
        } => ([x - r, y - r], [x + r, y + r]),
        c => bounds(&c.points()),
    }
}

fn holds(ring: &[V2], p: V2) -> bool {
    (0..ring.len()).fold(false, |odd, k| {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        let crosses = (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
        odd != crosses
    })
}

/// A point of an entity well inside the blank it belongs to.
fn middle(entity: &EntityType) -> Option<V2> {
    match entity {
        EntityType::Line(l) => Some([(l.start.x + l.end.x) / 2.0, (l.start.y + l.end.y) / 2.0]),
        e => {
            let (lo, hi) = contour_box(&contour(e)?);
            Some([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
        }
    }
}

/// The blanks among `entities`, biggest first; refused when a cut-out is not
/// a closed curve, which the laser could not cut.
pub fn blanks(entities: &[(Handle, EntityType)]) -> Result<Vec<FlatBlank>, String> {
    let on = |e: &EntityType, layer: &str| e.common().layer.eq_ignore_ascii_case(layer);
    let mut found: Vec<(FlatBlank, Vec<V2>, f64)> = Vec::new();
    for (handle, e) in entities.iter().filter(|(_, e)| on(e, CUT_OUTER)) {
        let c = contour(e).ok_or(
            "an outline on layer CUT_OUTER is not one closed polyline: join it (JOIN) and export \
             again",
        )?;
        let (lo, hi) = contour_box(&c);
        let ring = c.points();
        let blank = FlatBlank {
            outline: *handle,
            cut: vec![e.clone()],
            bends: Vec::new(),
            corner: lo,
            size: [hi[0] - lo[0], hi[1] - lo[1]],
            thickness: None,
        };
        let size = area(&ring).abs();
        found.push((blank, ring, size));
    }
    found.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (_, e) in entities {
        let (cut, bend) = (on(e, CUT_INNER), on(e, BEND_UP) || on(e, BEND_DOWN));
        if cut || bend {
            let Some(p) = middle(e) else {
                if cut {
                    return Err(
                        "a cut-out on layer CUT_INNER is not a circle or a closed polyline: \
                                join it (JOIN) and export again"
                            .into(),
                    );
                }
                continue;
            };
            // The smallest outline round it: a blank may lie in another's window.
            if let Some((blank, ..)) = found.iter_mut().rev().find(|(_, ring, _)| holds(ring, p)) {
                if cut {
                    blank.cut.push(e.clone());
                } else {
                    blank.bends.push(e.clone());
                }
            }
        } else if let (true, EntityType::Text(t)) = (on(e, BEND_NOTES), e) {
            // The title note stands under its blank's lower left corner.
            let Some((_, rest)) = t.value.split_once("|  t ") else {
                continue;
            };
            let Some((thickness, _)) = rest.split_once(" mm") else {
                continue;
            };
            let at = [t.insertion_point.x, t.insertion_point.y];
            if let Some((blank, ..)) = found.iter_mut().find(|(b, ..)| {
                (b.corner[0] - at[0]).abs() < 1e-3
                    && (0.0..=2.0 * t.height + 1e-3).contains(&(b.corner[1] - at[1]))
            }) {
                blank.thickness = Some(thickness.trim().to_string());
            }
        }
    }
    Ok(found.into_iter().map(|(b, ..)| b).collect())
}

impl FlatBlank {
    /// A file name saying what it is: `blank-253.6x192.3-t2`.
    pub fn name(&self) -> String {
        let one = |v: f64| short((v * 10.0).round() / 10.0);
        let t = self
            .thickness
            .as_ref()
            .map(|t| format!("-t{t}"))
            .unwrap_or_default();
        format!("blank-{}x{}{t}", one(self.size[0]), one(self.size[1]))
    }

    /// The blank as a drawing of its own.
    pub fn document(&self, with_bends: bool) -> Result<Document, String> {
        let mut doc = Document::with_version(DxfVersion::AC1015);
        doc.header.insertion_units = 4;
        for layer in draw::layers() {
            let kept = [CUT_OUTER, CUT_INNER].contains(&layer.name.as_str())
                || (with_bends && [BEND_UP, BEND_DOWN].contains(&layer.name.as_str()));
            if kept {
                let color = layer.color.unwrap_or_default();
                doc.layers
                    .add_or_replace(Layer::with_color(layer.name, color));
            }
        }
        let [ox, oy] = self.corner;
        let bends = if with_bends { &self.bends[..] } else { &[] };
        for e in self.cut.iter().chain(bends) {
            let layer = e.common().layer.to_ascii_uppercase();
            let mut out = match (e, contour(e)) {
                (EntityType::Line(l), _) => {
                    let mut l = l.clone();
                    for p in [&mut l.start, &mut l.end] {
                        *p = Vector3::new(p.x - ox, p.y - oy, 0.0);
                    }
                    EntityType::Line(l)
                }
                (_, Some(Contour::Circle { center, radius })) => {
                    let mut c = Circle::new();
                    c.center = Vector3::new(center[0] - ox, center[1] - oy, 0.0);
                    c.radius = radius;
                    EntityType::Circle(c)
                }
                (_, Some(Contour::Path(vertices))) => {
                    let mut p = LwPolyline::new();
                    for ([x, y], bulge) in vertices {
                        p.add_point_with_bulge(Vector2::new(x - ox, y - oy), bulge);
                    }
                    p.is_closed = true;
                    EntityType::LwPolyline(p)
                }
                _ => continue,
            };
            // Only the geometry and its layer: the drawing's own handles,
            // colours and extra data mean nothing in the new file.
            let common = out.common_mut();
            *common = Default::default();
            common.layer = layer;
            doc.add_entity(out).map_err(|e| e.to_string())?;
        }
        Ok(doc)
    }

    pub fn write(&self, path: &Path, with_bends: bool) -> Result<(), String> {
        let doc = self.document(with_bends)?;
        let bytes = DxfWriter::new(&doc)
            .with_version(DxfVersion::AC1015)
            .write_to_vec()
            .map_err(|e| e.to_string())?;
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// The files for `count` blanks from the one path the user chose: the path
/// itself for one, `-1`, `-2`, … before the extension for more.
pub fn paths(chosen: &str, count: usize) -> Vec<std::path::PathBuf> {
    let chosen = chosen.trim();
    let stem = match chosen.get(chosen.len().saturating_sub(4)..) {
        Some(end) if end.eq_ignore_ascii_case(".dxf") => &chosen[..chosen.len() - 4],
        _ => chosen,
    };
    if count == 1 {
        return vec![format!("{stem}.dxf").into()];
    }
    (1..=count)
        .map(|k| format!("{stem}-{k}.dxf").into())
        .collect()
}

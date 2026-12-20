// SPDX-License-Identifier: GPL-3.0-only
//! The flat blank as drawing entities, on the layers laser and punch
//! software expects. The layer names follow MitCad's flat pattern DXF
//! (`CUT_OUTER`, `BEND_UP`, `BEND_DOWN`, `BEND_TANGENT`).

use ocs_plugin_api::host::acadrust::entities::{Line, LwPolyline, Text};
use ocs_plugin_api::host::acadrust::{Color, Vector2, Vector3};
use ocs_plugin_api::host::{EntityType, LayerConfig, PreviewWire};

use crate::profile::FlatPattern;
use crate::table::short;

pub const CUT_OUTER: &str = "CUT_OUTER";
pub const BEND_UP: &str = "BEND_UP";
pub const BEND_DOWN: &str = "BEND_DOWN";
pub const BEND_TANGENT: &str = "BEND_TANGENT";
pub const BEND_NOTES: &str = "BEND_NOTES";

/// The layers of a blank and their colours.
pub fn layers() -> Vec<LayerConfig> {
    [
        (CUT_OUTER, Color::WHITE, "Outline of the flat blank (cut)"),
        (BEND_UP, Color::GREEN, "Bend lines, bend up"),
        (BEND_DOWN, Color::RED, "Bend lines, bend down"),
        (
            BEND_TANGENT,
            Color::GRAY,
            "Where each bend zone starts and ends",
        ),
        (BEND_NOTES, Color::YELLOW, "Bend notes (not cut)"),
    ]
    .into_iter()
    .map(|(name, color, description)| LayerConfig {
        name: name.to_string(),
        color: Some(color),
        linetype: None,
        lineweight: None,
        off: None,
        frozen: None,
        locked: None,
        plottable: None,
        transparency: None,
        description: Some(description.to_string()),
    })
    .collect()
}

/// What to draw besides the outline and the bend lines.
#[derive(Debug, Clone)]
pub struct Options {
    pub width: f64,
    pub notes: bool,
    pub tangents: bool,
    /// The sheet, for the title note.
    pub sheet: String,
}

fn line(layer: &str, a: [f64; 2], b: [f64; 2]) -> EntityType {
    let mut l = Line::from_coords(a[0], a[1], 0.0, b[0], b[1], 0.0);
    l.common.layer = layer.to_string();
    EntityType::Line(l)
}

fn text(layer: &str, value: String, at: [f64; 2], height: f64, rotation: f64) -> EntityType {
    let mut t = Text::with_value(value, Vector3::new(at[0], at[1], 0.0)).with_height(height);
    t.rotation = rotation;
    t.common.layer = layer.to_string();
    EntityType::Text(t)
}

/// A text height that reads at the blank's size.
pub fn note_height(flat: &FlatPattern, width: f64) -> f64 {
    let size = flat.length.min(width).max(1.0);
    ((size / 25.0) * 2.0).round().clamp(2.0, 50.0) / 2.0
}

/// The blank with its lower-left corner at `origin`.
pub fn blank(flat: &FlatPattern, origin: [f64; 3], options: &Options) -> Vec<EntityType> {
    let [ox, oy, _] = origin;
    let (l, w) = (flat.length, options.width);
    let mut out = Vec::new();

    let mut outline = LwPolyline::new();
    for (x, y) in [(0.0, 0.0), (l, 0.0), (l, w), (0.0, w)] {
        outline.add_point(Vector2::new(ox + x, oy + y));
    }
    outline.is_closed = true;
    outline.common.layer = CUT_OUTER.to_string();
    out.push(EntityType::LwPolyline(outline));

    for bend in &flat.bends {
        let layer = if bend.up { BEND_UP } else { BEND_DOWN };
        out.push(line(
            layer,
            [ox + bend.centre, oy],
            [ox + bend.centre, oy + w],
        ));
        if options.tangents {
            for x in [bend.start, bend.end] {
                out.push(line(BEND_TANGENT, [ox + x, oy], [ox + x, oy + w]));
            }
        }
    }

    if options.notes {
        let h = note_height(flat, w);
        for bend in &flat.bends {
            let f = &bend.fold;
            out.push(text(
                BEND_NOTES,
                format!(
                    "{} {} {}° R{}",
                    bend.number,
                    if bend.up { "UP" } else { "DOWN" },
                    short(f.angle_deg),
                    short(f.radius)
                ),
                // Beside the bend line, reading up, just over the blank.
                [ox + bend.centre - h * 0.3, oy + w + h * 0.5],
                h,
                std::f64::consts::FRAC_PI_2,
            ));
        }
        out.push(text(
            BEND_NOTES,
            format!(
                "BLANK {} x {} mm  |  {}  |  {} bend{}",
                short(l),
                short(w),
                options.sheet,
                flat.bends.len(),
                if flat.bends.len() == 1 { "" } else { "s" }
            ),
            [ox, oy - h * 1.8],
            h,
            0.0,
        ));
    }
    out
}

/// The blank's outline and bend lines as a cursor preview.
pub fn preview(flat: &FlatPattern, origin: [f64; 3], width: f64) -> Vec<PreviewWire> {
    let [ox, oy, oz] = origin;
    let l = flat.length;
    let mut wires = vec![PreviewWire::Polyline {
        points: vec![
            [ox, oy, oz],
            [ox + l, oy, oz],
            [ox + l, oy + width, oz],
            [ox, oy + width, oz],
            [ox, oy, oz],
        ],
        color: None,
    }];
    for bend in &flat.bends {
        let color = if bend.up {
            [0.3, 0.85, 0.3, 1.0]
        } else {
            [0.95, 0.35, 0.3, 1.0]
        };
        wires.push(PreviewWire::Polyline {
            points: vec![
                [ox + bend.centre, oy, oz],
                [ox + bend.centre, oy + width, oz],
            ],
            color: Some(color),
        });
    }
    wires
}

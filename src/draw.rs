// SPDX-License-Identifier: GPL-3.0-only
//! The flat blank as drawing entities, on the layers laser and punch
//! software expects. The layer names follow MitCad's flat pattern DXF
//! (`CUT_OUTER`, `BEND_UP`, `BEND_DOWN`, `BEND_TANGENT`).

use ocs_plugin_api::host::acadrust::entities::{
    Circle, Dimension, DimensionLinear, Line, LwPolyline, Text,
};
use ocs_plugin_api::host::acadrust::xdata::{ExtendedDataRecord, XDataValue};
use ocs_plugin_api::host::acadrust::{Color, Vector2, Vector3};
use ocs_plugin_api::host::{EntityType, LayerConfig, PreviewWire};

use crate::profile::FlatPattern;
use crate::table::short;
use crate::unfold::{Blank, Contour};

pub const CUT_OUTER: &str = "CUT_OUTER";
pub const CUT_INNER: &str = "CUT_INNER";
pub const BEND_UP: &str = "BEND_UP";
pub const BEND_DOWN: &str = "BEND_DOWN";
pub const BEND_TANGENT: &str = "BEND_TANGENT";
pub const BEND_NOTES: &str = "BEND_NOTES";
pub const BLANK_DIMS: &str = "BLANK_DIMS";

/// The layers of a blank and their colours.
pub fn layers() -> Vec<LayerConfig> {
    [
        (CUT_OUTER, Color::WHITE, "Outline of the flat blank (cut)"),
        (
            CUT_INNER,
            Color::CYAN,
            "Holes and cut-outs of the blank (cut)",
        ),
        (BEND_UP, Color::GREEN, "Bend lines, bend up"),
        (BEND_DOWN, Color::RED, "Bend lines, bend down"),
        (
            BEND_TANGENT,
            Color::GRAY,
            "Where each bend zone starts and ends",
        ),
        (BEND_NOTES, Color::YELLOW, "Bend notes (not cut)"),
        (
            BLANK_DIMS,
            Color::WHITE,
            "Dimensions of the blank and its bend lines (not cut)",
        ),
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
    /// The blank's size and where its bend lines lie.
    pub dims: bool,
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

/// A linear dimension whose text is `h` high whatever the drawing's
/// dimension style says, so it reads at the blank's size.
fn dimension(a: [f64; 2], b: [f64; 2], at: [f64; 2], upright: bool, h: f64) -> EntityType {
    let point = |p: [f64; 2]| Vector3::new(p[0], p[1], 0.0);
    let turn = if upright {
        std::f64::consts::FRAC_PI_2
    } else {
        0.0
    };
    let mut d = DimensionLinear::rotated(point(a), point(b), turn);
    d.definition_point = point(at);
    d.base.definition_point = point(at);
    // The style's variables this dimension has its own values of, by their
    // DXF group codes.
    let real = [
        (40, 1.0),       // DIMSCALE
        (41, 0.8 * h),   // DIMASZ, arrows
        (42, 0.3 * h),   // DIMEXO, extension line offset
        (44, 0.4 * h),   // DIMEXE, extension line past the dimension line
        (140, h),        // DIMTXT, text height
        (147, 0.35 * h), // DIMGAP
    ];
    let whole = [
        (73, 0),  // DIMTIH, text along the dimension line
        (74, 0),  // DIMTOH
        (77, 1),  // DIMTAD, text over the dimension line
        (78, 8),  // DIMZIN, no trailing zeros
        (271, 2), // DIMDEC, decimals
    ];
    let mut own = ExtendedDataRecord::new("ACAD");
    own.add_value(XDataValue::String("DSTYLE".into()));
    own.add_value(XDataValue::ControlString("{".into()));
    for (code, value) in real {
        own.add_value(XDataValue::Integer16(code));
        own.add_value(XDataValue::Real(value));
    }
    for (code, value) in whole {
        own.add_value(XDataValue::Integer16(code));
        own.add_value(XDataValue::Integer16(value));
    }
    own.add_value(XDataValue::ControlString("}".into()));
    d.base.common.extended_data.add_record(own);
    d.base.common.layer = BLANK_DIMS.to_string();
    EntityType::Dimension(Box::new(Dimension::Linear(d)))
}

/// The dimensions of a blank: its size, and in chains from edge to edge
/// where its bend lines lie, those at `xs` across its length and those at
/// `ys` across its height.
fn dimensions(
    [ox, oy]: [f64; 2],
    [l, w]: [f64; 2],
    xs: &[f64],
    ys: &[f64],
    h: f64,
    notes: bool,
) -> Vec<EntityType> {
    let chain = |stops: &[f64], end: f64| {
        let mut all = vec![0.0, end];
        all.extend(stops.iter().filter(|s| **s > 0.01 && **s < end - 0.01));
        all.sort_by(f64::total_cmp);
        all.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        all
    };
    let (xs, ys) = (chain(xs, l), chain(ys, w));
    let mut out = Vec::new();
    // Along the bottom, clear of the notes that stand there.
    let base = oy - if notes { 4.4 * h } else { 0.0 };
    let mut level = base - 3.0 * h;
    let mut across = |from: f64, to: f64, y: f64| {
        let (a, b) = ([ox + from, base], [ox + to, base]);
        out.push(dimension(a, b, [ox + to, y], false, h));
    };
    if xs.len() > 2 {
        for pair in xs.windows(2) {
            across(pair[0], pair[1], level);
        }
        level -= 3.0 * h;
    }
    across(0.0, l, level);
    // The height on the left, the bend lines on the right.
    let mut up = |x: f64, from: f64, to: f64, at: f64| {
        let (a, b) = ([x, oy + from], [x, oy + to]);
        out.push(dimension(a, b, [at, oy + to], true, h));
    };
    up(ox, 0.0, w, ox - 3.0 * h);
    if ys.len() > 2 {
        for pair in ys.windows(2) {
            up(ox + l, pair[0], pair[1], ox + l + 3.0 * h);
        }
    }
    out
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
        if let Some(sizes) = flat.finished_text(w, "x") {
            let note = format!("FINISHED {sizes}");
            out.push(text(BEND_NOTES, note, [ox, oy - h * 3.6], h, 0.0));
        }
    }
    if options.dims {
        let h = note_height(flat, w);
        let xs: Vec<f64> = flat.bends.iter().map(|b| b.centre).collect();
        out.extend(dimensions([ox, oy], [l, w], &xs, &[], h, options.notes));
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

fn cut(layer: &str, contour: &Contour, [ox, oy]: [f64; 2]) -> EntityType {
    match contour {
        Contour::Circle { center, radius } => {
            let mut c = Circle::new();
            c.center = Vector3::new(ox + center[0], oy + center[1], 0.0);
            c.radius = *radius;
            c.common.layer = layer.to_string();
            EntityType::Circle(c)
        }
        Contour::Path(vertices) => {
            let mut p = LwPolyline::new();
            for ([x, y], bulge) in vertices {
                p.add_point_with_bulge(Vector2::new(ox + x, oy + y), *bulge);
            }
            p.is_closed = true;
            p.common.layer = layer.to_string();
            EntityType::LwPolyline(p)
        }
    }
}

/// An unfolded part with its lower-left corner at `origin`.
pub fn unfolded(blank: &Blank, origin: [f64; 3], options: &Options) -> Vec<EntityType> {
    let [ox, oy, _] = origin;
    let at = |p: [f64; 2]| [ox + p[0], oy + p[1]];
    let mut out = vec![cut(CUT_OUTER, &blank.outer, [ox, oy])];
    out.extend(blank.inner.iter().map(|c| cut(CUT_INNER, c, [ox, oy])));
    for bend in &blank.bends {
        let layer = if bend.up { BEND_UP } else { BEND_DOWN };
        out.extend(bend.lines.iter().map(|[a, b]| line(layer, at(*a), at(*b))));
        if options.tangents {
            let zone = bend.tangents.iter();
            out.extend(zone.map(|[a, b]| line(BEND_TANGENT, at(*a), at(*b))));
        }
    }
    let small = blank.size[0].min(blank.size[1]).max(1.0);
    let h = ((small / 25.0) * 2.0).round().clamp(2.0, 50.0) / 2.0;
    if options.dims {
        // Bend lines that run askew have no place on either side.
        let lines = blank.bends.iter().flat_map(|b| &b.lines);
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for [a, b] in lines {
            if (a[0] - b[0]).abs() < 1e-3 {
                xs.push(a[0]);
            } else if (a[1] - b[1]).abs() < 1e-3 {
                ys.push(a[1]);
            }
        }
        out.extend(dimensions([ox, oy], blank.size, &xs, &ys, h, options.notes));
    }
    if options.notes {
        for bend in &blank.bends {
            // Just over the longest piece of the bend line, at its start.
            let long = |[a, b]: &[[f64; 2]; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
            let Some([a, b]) = bend.lines.iter().max_by(|p, q| long(p).total_cmp(&long(q))) else {
                continue;
            };
            // Read from below or from the right.
            let back = b[0] < a[0] - 1e-6 || ((b[0] - a[0]).abs() <= 1e-6 && b[1] < a[1]);
            let (a, b) = if back { (b, a) } else { (a, b) };
            let turn = (b[1] - a[1]).atan2(b[0] - a[0]);
            let (s, c) = turn.sin_cos();
            let place = [a[0] + h * (c - 0.4 * s), a[1] + h * (s + 0.4 * c)];
            let f = &bend.fold;
            let note = format!(
                "{} {} {}° R{}",
                bend.number,
                if bend.up { "UP" } else { "DOWN" },
                short(f.angle_deg),
                short(f.radius)
            );
            out.push(text(BEND_NOTES, note, at(place), h, turn));
        }
        let title = format!(
            "BLANK {} x {} mm  |  {}  |  {} bend{}",
            short(blank.size[0]),
            short(blank.size[1]),
            options.sheet,
            blank.bends.len(),
            if blank.bends.len() == 1 { "" } else { "s" }
        );
        out.push(text(BEND_NOTES, title, [ox, oy - h * 1.8], h, 0.0));
        if !blank.bends.is_empty() {
            let [a, b, c] = blank.finished.map(short);
            let note = format!("FINISHED {a} x {b} x {c} mm outside");
            out.push(text(BEND_NOTES, note, [ox, oy - h * 3.6], h, 0.0));
        }
    }
    out
}

/// An unfolded part as a cursor preview.
pub fn unfolded_preview(blank: &Blank, origin: [f64; 3]) -> Vec<PreviewWire> {
    let [ox, oy, oz] = origin;
    let at = |p: &[f64; 2]| [ox + p[0], oy + p[1], oz];
    // A perforated sheet's many holes would only slow the cursor down.
    let holes = blank.inner.iter().take(200);
    let mut wires: Vec<PreviewWire> = std::iter::once(&blank.outer)
        .chain(holes)
        .map(|c| {
            let ring = c.points();
            PreviewWire::Polyline {
                points: ring.iter().chain(ring.first()).map(at).collect(),
                color: None,
            }
        })
        .collect();
    for bend in &blank.bends {
        let color = if bend.up {
            [0.3, 0.85, 0.3, 1.0]
        } else {
            [0.95, 0.35, 0.3, 1.0]
        };
        wires.extend(bend.lines.iter().map(|[a, b]| PreviewWire::Polyline {
            points: vec![at(a), at(b)],
            color: Some(color),
        }));
    }
    wires
}

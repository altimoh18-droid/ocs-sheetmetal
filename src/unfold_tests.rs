// SPDX-License-Identifier: GPL-3.0-only
//! The unfold on solids made by Open CAD Studio's kernel: `tests/fixtures`
//! holds their faces and edges as `solid.boundary@1` answers them.

use super::*;
use crate::profile::{develop, profile_from_legs, Reference, Sheet};

fn part(name: &str) -> Solid {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    Solid::from_rows(
        v["faces"].as_array().unwrap(),
        v["edges"].as_array().unwrap(),
    )
    .unwrap()
}

fn steel() -> Method {
    Method::din6935()
}

/// What `SM_FLAT` gives for the same part from its side profile.
fn from_profile(legs: &[f64], angles: &[f64], thickness: f64, radius: f64) -> f64 {
    let sheet = Sheet {
        thickness,
        radius,
        method: steel(),
        reference: Reference::Outside,
    };
    develop(&profile_from_legs(legs, angles).unwrap(), false, &sheet)
        .unwrap()
        .length
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Length across the bends and along them, whichever way the blank lies.
fn sides(blank: &Blank, along: f64) -> f64 {
    let [x, y] = blank.size;
    if near(x, along) {
        y
    } else {
        assert!(near(y, along), "{:?}", blank.size);
        x
    }
}

#[test]
fn a_channel_unfolds_to_the_blank_of_its_profile() {
    let blank = unfold(&part("channel"), &steel(), 9.0, false).unwrap();
    let flat = from_profile(&[50.0, 100.0, 50.0], &[90.0, 90.0], 2.0, 2.0);
    assert!(near(blank.thickness, 2.0));
    assert!(near(sides(&blank, 300.0), flat), "{:?} {flat}", blank.size);
    assert_eq!(blank.bends.len(), 2);
    for bend in &blank.bends {
        // Seen from inside, both flanges come up.
        assert!(bend.up && !bend.sharp);
        assert!(near(bend.fold.angle_deg, 90.0) && near(bend.fold.radius, 2.0));
        assert_eq!(bend.lines.len(), 1);
        assert!(near(dist2(bend.lines[0][0], bend.lines[0][1]), 300.0));
    }
    // A plain rectangle: four corners, nothing cut out, no doubts.
    assert!(
        matches!(&blank.outer, Contour::Path(v) if v.len() == 4),
        "{:?}",
        blank.outer
    );
    assert!(
        blank.inner.is_empty() && blank.warnings.is_empty(),
        "{:?}",
        blank.warnings
    );
    assert!(near(blank.area, flat * 300.0));
    let [l, w, h] = blank.finished;
    assert!(
        near(l, 300.0) && near(w, 100.0) && near(h, 50.0),
        "{:?}",
        blank.finished
    );
    // From the other side the bends go down and the blank keeps its size.
    let back = unfold(&part("channel"), &steel(), 9.0, true).unwrap();
    assert!(back.bends.iter().all(|b| !b.up));
    assert!(near(sides(&back, 300.0), flat));
}

#[test]
fn bend_lines_lie_where_the_profile_puts_them() {
    let blank = unfold(&part("channel"), &steel(), 2.0, false).unwrap();
    let sheet = Sheet {
        thickness: 2.0,
        radius: 2.0,
        method: steel(),
        reference: Reference::Outside,
    };
    let vertices = profile_from_legs(&[50.0, 100.0, 50.0], &[90.0, 90.0]).unwrap();
    let flat = develop(&vertices, false, &sheet).unwrap();
    let across = usize::from(near(blank.size[0], 300.0));
    let mut found: Vec<f64> = blank.bends.iter().map(|b| b.lines[0][0][across]).collect();
    found.sort_by(f64::total_cmp);
    for (a, b) in found.iter().zip(&flat.bends) {
        assert!(near(*a, b.centre), "{found:?} {:?}", flat.bends);
    }
}

#[test]
fn a_channel_drawn_with_sharp_corners_takes_the_shop_radius() {
    let blank = unfold(&part("channel_sharp"), &steel(), 2.0, false).unwrap();
    let flat = from_profile(&[50.0, 100.0, 50.0], &[90.0, 90.0], 2.0, 2.0);
    assert!(near(sides(&blank, 300.0), flat), "{:?} {flat}", blank.size);
    assert!(blank.bends.iter().all(|b| b.up && b.sharp));
    assert!(
        matches!(&blank.outer, Contour::Path(v) if v.len() == 4),
        "{:?}",
        blank.outer
    );
    assert!(
        blank.warnings[0].contains("2 bends"),
        "{:?}",
        blank.warnings
    );
    // The same from the outside, where other setbacks are taken off.
    let back = unfold(&part("channel_sharp"), &steel(), 2.0, true).unwrap();
    assert!(near(sides(&back, 300.0), flat), "{:?}", back.size);
}

#[test]
fn a_z_profile_bends_both_ways() {
    let blank = unfold(&part("zed"), &steel(), 1.5, false).unwrap();
    let flat = from_profile(&[40.0, 60.0, 40.0], &[90.0, -90.0], 1.5, 1.5);
    assert!(near(sides(&blank, 120.0), flat), "{:?} {flat}", blank.size);
    let ups = blank.bends.iter().filter(|b| b.up).count();
    assert_eq!((ups, blank.bends.len()), (1, 2));
}

#[test]
fn holes_come_along_in_their_true_size_and_place() {
    let blank = unfold(&part("channel_holes"), &steel(), 2.0, false).unwrap();
    assert_eq!(blank.inner.len(), 3);
    let mut circles: Vec<(f64, V2)> = blank
        .inner
        .iter()
        .filter_map(|c| match c {
            Contour::Circle { center, radius } => Some((*radius, *center)),
            Contour::Path(_) => None,
        })
        .collect();
    circles.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(near(circles[0].0, 6.0) && near(circles[1].0, 10.0));
    // 20 across the web and 140 along it, as in the part.
    let apart = sub2(circles[1].1, circles[0].1);
    let (a, b) = (apart[0].abs(), apart[1].abs());
    assert!(near(a.min(b), 20.0) && near(a.max(b), 140.0), "{apart:?}");
    let slot = blank
        .inner
        .iter()
        .find(|c| matches!(c, Contour::Path(_)))
        .unwrap();
    assert!(near(area(&slot.points()).abs(), 400.0));
    let flat = from_profile(&[50.0, 100.0, 50.0], &[90.0, 90.0], 2.0, 2.0);
    let holes = std::f64::consts::PI * 136.0 + 400.0;
    assert!(near(blank.area, flat * 300.0 - holes));
}

#[test]
fn a_bend_line_stops_at_a_hole_through_the_bend() {
    let blank = unfold(&part("channel_bend_hole"), &steel(), 2.0, false).unwrap();
    assert_eq!(blank.inner.len(), 1);
    let mut pieces: Vec<usize> = blank.bends.iter().map(|b| b.lines.len()).collect();
    pieces.sort_unstable();
    assert_eq!(pieces, [1, 2]);
    let cut = blank.bends.iter().find(|b| b.lines.len() == 2).unwrap();
    let whole: f64 = cut.lines.iter().map(|[a, b]| dist2(*a, *b)).sum();
    assert!(near(whole, 280.0), "{whole}");
    // The cut-out reaches 6 mm past the bend zone on either flange.
    let ring = blank.inner[0].points();
    assert!(near(area(&ring).abs(), 20.0 * (12.0 + cut.fold.allowance)));
}

#[test]
fn a_flat_plate_is_its_own_blank() {
    let blank = unfold(&part("plate"), &steel(), 2.0, false).unwrap();
    assert!(blank.bends.is_empty() && near(blank.thickness, 3.0));
    let [x, y] = blank.size;
    assert!(near(x.max(y), 80.0) && near(x.min(y), 50.0));
    let Contour::Path(v) = &blank.outer else {
        panic!("{:?}", blank.outer)
    };
    // The rounded corner stays one arc.
    assert_eq!(
        (v.len(), v.iter().filter(|(_, b)| *b != 0.0).count()),
        (5, 1)
    );
    assert!(matches!(blank.inner[..], [Contour::Circle { radius, .. }] if near(radius, 5.0)));
}

#[test]
fn a_tray_opens_at_its_corners() {
    let blank = unfold(&part("tray"), &steel(), 1.0, false).unwrap();
    assert_eq!(blank.bends.len(), 4);
    assert!(blank.bends.iter().all(|b| b.up));
    let across = from_profile(&[30.0, 100.0, 30.0], &[90.0, 90.0], 1.0, 1.0);
    let along = from_profile(&[30.0, 200.0, 30.0], &[90.0, 90.0], 1.0, 1.0);
    let [x, y] = blank.size;
    assert!(
        near(x.max(y), along) && near(x.min(y), across),
        "{:?}",
        blank.size
    );
    assert!(blank
        .warnings
        .iter()
        .any(|w| w.contains("closes on itself")));
}

#[test]
fn a_tube_opens_along_one_edge() {
    let blank = unfold(&part("tube"), &steel(), 2.0, false).unwrap();
    assert_eq!(blank.bends.len(), 3);
    assert!(blank
        .warnings
        .iter()
        .any(|w| w.contains("closes on itself")));
}

#[test]
fn what_is_no_bent_sheet_is_refused_in_words() {
    for (name, words) in [
        ("welded", "welded"),
        ("thick", "thick"),
        ("rod", "not a sheet part"),
    ] {
        let e = unfold(&part(name), &steel(), 2.0, false);
        println!("{name}: {e:?}");
        assert!(e.unwrap_err().contains(words), "{name}");
    }
}

#[test]
fn the_blank_is_drawn_on_the_cutting_layers() {
    use ocs_plugin_api::host::EntityType as E;
    let blank = unfold(&part("channel_holes"), &steel(), 2.0, false).unwrap();
    let options = crate::draw::Options {
        width: 0.0,
        notes: true,
        tangents: true,
        dims: true,
        sheet: "t 2 mm".into(),
    };
    let drawn = crate::draw::unfolded(&blank, [10.0, 20.0, 0.0], &options);
    let on = |layer: &str| drawn.iter().filter(|e| e.common().layer == layer).count();
    assert_eq!(on("CUT_OUTER"), 1);
    assert_eq!(on("CUT_INNER"), 3);
    assert_eq!(on("BEND_UP"), 2);
    assert_eq!(on("BEND_TANGENT"), 4);
    assert_eq!(on("BEND_NOTES"), 4);
    // Length, height and a chain of three past the two bend lines.
    let mut sizes: Vec<f64> = drawn
        .iter()
        .filter_map(|e| match e {
            E::Dimension(d) => Some(d.base().actual_measurement),
            _ => None,
        })
        .collect();
    assert_eq!((sizes.len(), on("BLANK_DIMS")), (5, 5));
    sizes.sort_by(f64::total_cmp);
    assert!(near(
        sizes[0] + sizes[1] + sizes[2],
        blank.size[1].min(blank.size[0])
    ));
    assert!(near(sizes[4], blank.size[0].max(blank.size[1])));
    assert_eq!(
        drawn.iter().filter(|e| matches!(e, E::Circle(_))).count(),
        2
    );
    let E::LwPolyline(outline) = &drawn[0] else {
        panic!("the outline is a polyline")
    };
    assert!(outline.is_closed && outline.vertices.iter().all(|v| v.location.x > 10.0 - 1e-6));
}

// ---- relief cuts and DXF files -----------------------------------------------------------------

use crate::relief::{relieve, Relief, Shape};

fn relief(shape: Shape) -> Relief {
    Relief {
        shape,
        width: 0.0,
        depth: 0.0,
    }
}

/// Whether the point lies in the blank's material.
fn in_sheet(blank: &Blank, p: V2) -> bool {
    let ring = blank.outer.points();
    (0..ring.len()).fold(false, |odd, k| {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        let crosses = (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
        odd != crosses
    })
}

#[test]
fn a_flange_narrower_than_its_plate_gets_a_slot_on_either_side() {
    let plain = unfold(&part("tab"), &steel(), 2.0, false).unwrap();
    assert_eq!(plain.bends.len(), 1);
    let mut warned = plain.clone();
    relieve(&mut warned, relief(Shape::None)).unwrap();
    assert_eq!(warned.outer, plain.outer);
    assert!(
        warned.warnings[0].contains("tear in 2 places"),
        "{:?}",
        warned.warnings
    );

    let mut square = plain.clone();
    relieve(&mut square, relief(Shape::Square)).unwrap();
    // Two slots as wide as the sheet is thick, 2 + 2 mm into the plate.
    assert!(
        near(plain.area - square.area, 2.0 * 2.0 * 4.0),
        "{}",
        plain.area - square.area
    );
    assert_eq!(square.size, plain.size);
    // The flange keeps its width: the bend line is as long as before.
    let long = |b: &Blank| dist2(b.bends[0].lines[0][0], b.bends[0].lines[0][1]);
    assert!(near(long(&square), 40.0) && near(long(&plain), 40.0));

    let mut round = plain.clone();
    let wide = Relief {
        shape: Shape::Round,
        width: 3.0,
        depth: 5.0,
    };
    relieve(&mut round, wide).unwrap();
    let slot = 3.0 * 3.5 + std::f64::consts::PI * 1.5 * 1.5 / 2.0;
    let Contour::Path(v) = &round.outer else {
        panic!()
    };
    // Their ends are true arcs.
    assert_eq!(v.iter().filter(|(_, b)| b.abs() > 0.9).count(), 2, "{v:?}");
    let cut = plain.area - round.area;
    assert!((cut - 2.0 * slot).abs() < 0.02, "{cut} {slot}");
}

#[test]
fn reliefs_modelled_in_the_part_are_left_alone() {
    let plain = unfold(&part("tab_relieved"), &steel(), 2.0, false).unwrap();
    let mut blank = plain.clone();
    relieve(&mut blank, relief(Shape::Square)).unwrap();
    assert_eq!(blank, plain);
}

#[test]
fn tray_corners_are_cut_where_their_bends_meet() {
    let plain = unfold(&part("tray"), &steel(), 1.0, false).unwrap();
    for shape in [Shape::Square, Shape::Round] {
        let mut blank = plain.clone();
        relieve(&mut blank, relief(shape)).unwrap();
        assert!(blank.area < plain.area);
        assert!(
            blank.warnings.iter().any(|w| w.contains("4 relief cuts")),
            "{:?}",
            blank.warnings
        );
        // The point the bend lines of a corner meet in is gone.
        let (across, along): (Vec<&[V2; 2]>, Vec<&[V2; 2]>) = blank
            .bends
            .iter()
            .flat_map(|b| &b.lines)
            .partition(|[a, b]| (a[0] - b[0]).abs() < 1e-6);
        assert_eq!((across.len(), along.len()), (2, 2));
        for v in &across {
            for h in &along {
                assert!(!in_sheet(&blank, [v[0][0], h[0][1]]));
            }
        }
        // The flanges keep their full height.
        assert!(near(blank.size[0], plain.size[0]) && near(blank.size[1], plain.size[1]));
    }
}

#[test]
fn a_plain_channel_needs_no_relief() {
    let mut blank = unfold(&part("channel_holes"), &steel(), 2.0, false).unwrap();
    let plain = blank.clone();
    relieve(&mut blank, relief(Shape::Round)).unwrap();
    assert_eq!(blank, plain);
}

#[test]
fn only_the_blanks_are_written_to_dxf() {
    use ocs_plugin_api::host::acadrust::entities::{Line, Text};
    use ocs_plugin_api::host::acadrust::Vector3;
    use ocs_plugin_api::host::{EntityType as E, Handle};
    let options = |sheet: &str| crate::draw::Options {
        width: 0.0,
        notes: true,
        tangents: true,
        dims: true,
        sheet: sheet.into(),
    };
    let channel = unfold(&part("channel_holes"), &steel(), 2.0, false).unwrap();
    let mut tray = unfold(&part("tray"), &steel(), 1.0, false).unwrap();
    relieve(&mut tray, relief(Shape::Round)).unwrap();
    let mut all = crate::draw::unfolded(&channel, [500.0, 80.0, 0.0], &options("t 2 mm, Steel"));
    all.extend(crate::draw::unfolded(
        &tray,
        [-900.0, 20.0, 0.0],
        &options("t 1 mm, Steel"),
    ));
    // Other things of the drawing.
    all.push(E::Line(Line::from_coords(
        500.0, 80.0, 0.0, 600.0, 90.0, 0.0,
    )));
    all.push(E::Text(Text::with_value(
        "PART 7",
        Vector3::new(510.0, 90.0, 0.0),
    )));
    let drawing: Vec<(Handle, E)> = all
        .into_iter()
        .enumerate()
        .map(|(k, e)| (Handle::new(100 + k as u64), e))
        .collect();
    let found = crate::dxf::blanks(&drawing).unwrap();
    assert_eq!(found.len(), 2);
    let one = found.iter().find(|b| b.cut.len() == 4).unwrap();
    assert_eq!(one.bends.len(), 2);
    assert_eq!(one.name(), "blank-300x192.3-t2");
    let other = found.iter().find(|b| b.cut.len() == 1).unwrap();
    assert_eq!(
        (other.bends.len(), other.thickness.as_deref()),
        (4, Some("1"))
    );

    let dir = std::env::temp_dir().join("ocs-sheetmetal-dxf");
    std::fs::create_dir_all(&dir).unwrap();
    for (blank, name) in [(one, "channel"), (other, "tray")] {
        blank.write(&dir.join(format!("{name}.dxf")), true).unwrap();
        let cut = dir.join(format!("{name}-cut.dxf"));
        blank.write(&cut, false).unwrap();
        let text = std::fs::read_to_string(cut).unwrap();
        assert!(text.contains("CUT_OUTER") && !text.contains("BEND_"));
        assert!(!text.contains("BLANK_DIMS"));
    }
    let names = |chosen: &str, n: usize| -> Vec<String> {
        crate::dxf::paths(chosen, n)
            .iter()
            .map(|p| p.display().to_string())
            .collect()
    };
    assert_eq!(names("a.DXF", 1), ["a.dxf"]);
    assert_eq!(names("a", 2), ["a-1.dxf", "a-2.dxf"]);
}

#[test]
fn an_open_outline_is_not_exported() {
    use ocs_plugin_api::host::acadrust::entities::Line;
    use ocs_plugin_api::host::{EntityType as E, Handle};
    let mut l = Line::from_coords(0.0, 0.0, 0.0, 10.0, 0.0, 0.0);
    l.common.layer = "CUT_OUTER".into();
    let e = crate::dxf::blanks(&[(Handle::new(1), E::Line(l))]).unwrap_err();
    assert!(e.contains("closed polyline"));
}

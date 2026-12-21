// SPDX-License-Identifier: MIT
//
// Copyright (c) 2026 MitCad contributors
//
// Ported from MitCad (https://github.com/mitcad/Mitcad),
// `core/model/src/sheet/allowance_table.rs`, under the MIT License; the full
// notice is in `LICENSES/MIT-MitCad.txt`. Changes for Open CAD Studio: the
// model's expression language and the unfold equation are left out, number
// formatting is local, and the shipped tables also give the K-factor they were
// worked out with.
//
//! Bend tables: a fold's bend allowance or bend deduction by the sheet's
//! thickness, the inside radius and the bend angle, linear between its rows.
//! The table's CSV form (import and export) and the tables shipped with the
//! plugin live here too.

/// What the values of a bend table are: the developed length of the fold
/// (its bend allowance) or its bend deduction, `2 (r + t) tan(angle / 2)`
/// less the allowance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BendTableValues {
    #[default]
    Allowance,
    Deduction,
}

impl BendTableValues {
    pub fn word(self) -> &'static str {
        match self {
            BendTableValues::Allowance => "allowance",
            BendTableValues::Deduction => "deduction",
        }
    }
}

/// A row of a bend table: the value of a fold of a sheet `thickness` thick
/// (mm) with the inside `radius` (mm), bent `angle_deg` degrees (90 for a
/// right angle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BendTableRow {
    pub thickness: f64,
    pub radius: f64,
    pub angle_deg: f64,
    pub value: f64,
}

/// How near two keys of a table are the same row (mm and degrees).
const SAME: f64 = 1e-6;

/// A number as a person writes it: at most three decimals, no trailing zeros.
pub fn short(value: f64) -> String {
    let text = format!("{:.3}", value);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

/// The rows of a bend table, checked: at least one; every number finite;
/// thicknesses positive, radii 0 or more, angles more than 0 and less than
/// a full turn (below 180 degrees for deductions); allowances positive; no
/// two rows of one fold with different values.
pub fn check_rows(values: BendTableValues, rows: &[BendTableRow]) -> Result<(), String> {
    if rows.is_empty() {
        return Err("the bend table has no rows".into());
    }
    for row in rows {
        let fold = || {
            format!(
                "{} mm sheet, radius {} mm, {}°",
                short(row.thickness),
                short(row.radius),
                short(row.angle_deg)
            )
        };
        if ![row.thickness, row.radius, row.angle_deg, row.value]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err("a row of the bend table has a value that is not a number".into());
        }
        if row.thickness <= 0.0 {
            return Err("a row of the bend table has a thickness of 0 mm or less".into());
        }
        if row.radius < 0.0 {
            return Err("a row of the bend table has a negative inside radius".into());
        }
        if row.angle_deg <= 0.0 || row.angle_deg >= 360.0 {
            return Err(format!(
                "a row of the bend table has an angle of {}°: angles are more than 0° and less \
                 than 360°",
                short(row.angle_deg)
            ));
        }
        if values == BendTableValues::Deduction && row.angle_deg >= 180.0 - SAME {
            return Err(format!(
                "the bend table's row for {} gives a deduction, which a fold of 180° or more \
                 does not have: give allowances instead",
                fold()
            ));
        }
        if values == BendTableValues::Allowance && row.value <= 0.0 {
            return Err(format!(
                "the bend table's row for {} gives an allowance of 0 mm or less",
                fold()
            ));
        }
    }
    for (i, a) in rows.iter().enumerate() {
        if rows[..i].iter().any(|b| {
            (a.thickness - b.thickness).abs() <= SAME
                && (a.radius - b.radius).abs() <= SAME
                && (a.angle_deg - b.angle_deg).abs() <= SAME
                && a.value != b.value
        }) {
            return Err(format!(
                "two rows of the bend table give different values for a fold of {} mm sheet, \
                 radius {} mm, {}°",
                short(a.thickness),
                short(a.radius),
                short(a.angle_deg)
            ));
        }
    }
    Ok(())
}

/// Where a fold lies outside a table: the key that is out of range, the
/// range of that key among the rows the fold narrowed to, and the keys of
/// the rows it narrowed to before.
struct Gap {
    key: usize,
    low: f64,
    high: f64,
    within: Vec<f64>,
}

fn key(row: &BendTableRow, key: usize) -> f64 {
    match key {
        0 => row.thickness,
        1 => row.radius,
        _ => row.angle_deg,
    }
}

/// The table's value at `at` (thickness, radius, angle in degrees): rows
/// matching a key within [`SAME`] narrow the table to them; between two
/// keys the values of both are taken and the value is linear between them;
/// the thickness first, then the radius, then the angle.
fn value_at(
    rows: &[&BendTableRow],
    at: [f64; 3],
    k: usize,
    within: &mut Vec<f64>,
) -> Result<f64, Gap> {
    if k == 3 {
        return Ok(rows[0].value);
    }
    let mut keys: Vec<f64> = rows.iter().map(|row| key(row, k)).collect();
    keys.sort_by(f64::total_cmp);
    keys.dedup_by(|a, b| (*a - *b).abs() <= SAME);
    let slice = |value: f64| {
        rows.iter()
            .copied()
            .filter(|row| (key(row, k) - value).abs() <= SAME)
            .collect::<Vec<_>>()
    };
    let x = at[k];
    let deeper = |value: f64, within: &mut Vec<f64>| {
        within.push(value);
        let found = value_at(&slice(value), at, k + 1, within);
        within.pop();
        found
    };
    if let Some(&same) = keys.iter().find(|v| (**v - x).abs() <= SAME) {
        return deeper(same, within);
    }
    let below = keys.iter().copied().rev().find(|v| *v < x);
    let above = keys.iter().copied().find(|v| *v > x);
    match (below, above) {
        (Some(low), Some(high)) => {
            let a = deeper(low, within)?;
            let b = deeper(high, within)?;
            Ok(a + (b - a) * (x - low) / (high - low))
        }
        _ => Err(Gap {
            key: k,
            low: keys[0],
            high: keys[keys.len() - 1],
            within: within.clone(),
        }),
    }
}

/// The value a bend table gives a fold of `thickness`, `radius` (mm) and
/// `angle_deg` (degrees, without its sign): a row's own value where its
/// keys match the fold's, else linear between the rows around it (the
/// thickness first, then the radius, then the angle). A fold outside the
/// rows is refused in words, naming the range it misses.
pub fn table_value(
    rows: &[BendTableRow],
    thickness: f64,
    radius: f64,
    angle_deg: f64,
) -> Result<f64, String> {
    let all: Vec<&BendTableRow> = rows.iter().collect();
    if all.is_empty() {
        return Err("the bend table has no rows".into());
    }
    value_at(&all, [thickness, radius, angle_deg], 0, &mut Vec::new()).map_err(|gap| {
        let what = match gap.key {
            0 => format!(
                "its thicknesses run from {} to {} mm",
                short(gap.low),
                short(gap.high)
            ),
            1 => format!(
                "its inside radii for {} mm sheet run from {} to {} mm",
                short(gap.within[0]),
                short(gap.low),
                short(gap.high)
            ),
            _ => format!(
                "its angles for {} mm sheet with an inside radius of {} mm run from {}° to {}°",
                short(gap.within[0]),
                short(gap.within[1]),
                short(gap.low),
                short(gap.high)
            ),
        };
        format!(
            "the bend table does not reach a fold of {} mm sheet with an inside radius of {} mm \
             bent {}°: {what}",
            short(thickness),
            short(radius),
            short(angle_deg)
        )
    })
}

/// The developed length of a fold bent `angle_deg` degrees by a bend table:
/// the table's value, a deduction turned into the allowance
/// `2 (r + t) tan(angle / 2) - deduction`.
pub fn table_allowance(
    values: BendTableValues,
    rows: &[BendTableRow],
    thickness: f64,
    radius: f64,
    angle_deg: f64,
) -> Result<f64, String> {
    let degrees = angle_deg.abs();
    let value = table_value(rows, thickness, radius, degrees)?;
    match values {
        BendTableValues::Allowance => Ok(value),
        BendTableValues::Deduction => {
            if degrees >= 180.0 - SAME {
                return Err(format!(
                    "a fold bent {}° has no bend deduction: the bend table of deductions does not \
                     apply to it; give the table as allowances",
                    short(degrees)
                ));
            }
            Ok(2.0 * (radius + thickness) * (degrees.to_radians() / 2.0).tan() - value)
        }
    }
}

/// A bend table shipped with the plugin: its id, its name and its rows.
pub struct BendTablePreset {
    pub id: &'static str,
    pub label: &'static str,
    /// kg per dm³ (g per cm³).
    pub density: f64,
    thicknesses: &'static [f64],
    radii: &'static [f64],
}

/// The angles of the shipped tables' rows, degrees. Their allowances grow
/// in proportion to the angle, so rows between would add nothing.
const PRESET_ANGLES: [f64; 3] = [5.0, 90.0, 180.0];

/// The DIN 6935 correction factor `k` of a fold of inside radius `r` in
/// sheet `t` thick: `0.65 + 0.5 lg(r / t)`, 1 from `r / t = 5` on. The
/// neutral surface lies `k t / 2` from the inside, so the usual K-factor
/// (the neutral surface at `K t`) is `k / 2`.
pub fn din6935_k(radius: f64, thickness: f64) -> f64 {
    let ratio = radius / thickness;
    if ratio >= 5.0 {
        1.0
    } else {
        (0.65 + 0.5 * ratio.log10()).clamp(0.0, 1.0)
    }
}

/// The sheet thicknesses and inside radii of the shipped tables, mm.
const THICKNESSES: &[f64] = &[
    0.4, 0.5, 0.6, 0.7, 0.75, 0.8, 0.9, 1.0, 1.2, 1.25, 1.5, 1.6, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0,
    8.0, 10.0, 12.0,
];
const RADII: &[f64] = &[
    0.4, 0.5, 0.8, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 25.0,
];

/// The tables shipped with the plugin: starting values for air bending on a
/// press brake, worked out by the correction factor of DIN 6935. That factor
/// knows the radius and the thickness, not the material, so the tables of
/// different materials start equal; measured values of one's own tooling
/// replace them. The density is for the blank's weight.
pub static BEND_TABLE_PRESETS: [BendTablePreset; 8] = [
    BendTablePreset {
        id: "steel",
        label: "Steel (mild)",
        density: 7.85,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "galvanised",
        label: "Galvanised steel",
        density: 7.85,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "ss304",
        label: "Stainless steel 304",
        density: 7.9,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "ss316",
        label: "Stainless steel 316",
        density: 8.0,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "ss430",
        label: "Stainless steel 430",
        density: 7.7,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "aluminium",
        label: "Aluminium",
        density: 2.7,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "brass",
        label: "Brass",
        density: 8.5,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
    BendTablePreset {
        id: "copper",
        label: "Copper",
        density: 8.9,
        thicknesses: THICKNESSES,
        radii: RADII,
    },
];

impl BendTablePreset {
    /// The shipped table of an id.
    pub fn find(id: &str) -> Option<&'static BendTablePreset> {
        // The stainless table's name before 304 and 316 were told apart.
        let id = if id == "stainless_steel" { "ss304" } else { id };
        BEND_TABLE_PRESETS.iter().find(|p| p.id == id)
    }

    /// The thickness range this table covers, mm.
    pub fn thickness_range(&self) -> (f64, f64) {
        (
            self.thicknesses[0],
            self.thicknesses[self.thicknesses.len() - 1],
        )
    }

    /// The inside radius range this table covers, mm.
    pub fn radius_range(&self) -> (f64, f64) {
        (self.radii[0], self.radii[self.radii.len() - 1])
    }

    /// Its rows: allowances in millimetres to three decimals.
    pub fn rows(&self) -> Vec<BendTableRow> {
        let mut rows = Vec::new();
        for &t in self.thicknesses {
            for &r in self.radii {
                let k = din6935_k(r, t);
                for angle_deg in PRESET_ANGLES {
                    let allowance = angle_deg.to_radians() * (r + k * t / 2.0);
                    rows.push(BendTableRow {
                        thickness: t,
                        radius: r,
                        angle_deg,
                        value: (allowance * 1000.0).round() / 1000.0,
                    });
                }
            }
        }
        rows
    }
}

/// A bend table as CSV: a header `thickness_mm,radius_mm,angle_deg,` and
/// `allowance_mm` or `deduction_mm`, then a line per row.
pub fn write_csv(values: BendTableValues, rows: &[BendTableRow]) -> String {
    let mut csv = format!("thickness_mm,radius_mm,angle_deg,{}_mm\r\n", values.word());
    for row in rows {
        csv.push_str(&format!(
            "{},{},{},{}\r\n",
            row.thickness, row.radius, row.angle_deg, row.value
        ));
    }
    csv
}

/// A bend table read from CSV text: a header naming the columns
/// `thickness`, `radius`, `angle` and one of `allowance` and `deduction`
/// (any order, any case, a unit suffix `_mm` or `_deg` allowed), then a
/// line per row. Commas, semicolons or tabs separate the cells; with
/// semicolons or tabs a decimal comma is read too. Empty lines and lines
/// starting with `#` are skipped. A cell that is not a number is refused
/// with its line.
pub fn read_csv(text: &str) -> Result<(BendTableValues, Vec<BendTableRow>), String> {
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(i, line)| (i + 1, line.trim().trim_start_matches('\u{feff}')))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
    let (_, header) = lines
        .next()
        .ok_or("the bend table's CSV text is empty: it needs a header and rows")?;
    let separator = if header.contains(';') {
        ';'
    } else if header.contains('\t') {
        '\t'
    } else {
        ','
    };
    let names: Vec<String> = header
        .split(separator)
        .map(|cell| {
            let cell = cell.trim().trim_matches('"').trim().to_ascii_lowercase();
            cell.trim_end_matches("_mm")
                .trim_end_matches("_deg")
                .trim_end_matches(" (mm)")
                .trim_end_matches(" (deg)")
                .trim()
                .to_owned()
        })
        .collect();
    let column = |name: &str| names.iter().position(|n| n == name);
    let (Some(t), Some(r), Some(a)) = (column("thickness"), column("radius"), column("angle"))
    else {
        return Err(
            "the bend table's CSV header must name the columns thickness, radius, angle \
                    and allowance or deduction"
                .into(),
        );
    };
    let (values, v) = match (column("allowance"), column("deduction")) {
        (Some(v), None) => (BendTableValues::Allowance, v),
        (None, Some(v)) => (BendTableValues::Deduction, v),
        _ => {
            return Err(
                "the bend table's CSV header must name one column of allowances or \
                        deductions, not both"
                    .into(),
            );
        }
    };
    let mut rows = Vec::new();
    for (line, text) in lines {
        let cells: Vec<&str> = text.split(separator).map(str::trim).collect();
        let number = |index: usize, what: &str| -> Result<f64, String> {
            let cell = cells
                .get(index)
                .copied()
                .unwrap_or("")
                .trim_matches('"')
                .trim();
            let cell = if separator == ',' {
                cell.to_owned()
            } else {
                cell.replace(',', ".")
            };
            cell.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("line {line} of the bend table's CSV text has no {what}"))
        };
        rows.push(BendTableRow {
            thickness: number(t, "thickness")?,
            radius: number(r, "radius")?,
            angle_deg: number(a, "angle")?,
            value: number(v, values.word())?,
        });
    }
    check_rows(values, &rows)?;
    Ok((values, rows))
}

#[cfg(test)]
mod tests {
    // Tests ported from MitCad's `allowance_table_tests.rs` (MIT, see above).
    use super::*;

    fn row(thickness: f64, radius: f64, angle_deg: f64, value: f64) -> BendTableRow {
        BendTableRow {
            thickness,
            radius,
            angle_deg,
            value,
        }
    }

    fn grid() -> Vec<BendTableRow> {
        vec![
            row(1.0, 1.0, 60.0, 1.6),
            row(1.0, 1.0, 120.0, 2.4),
            row(1.0, 3.0, 60.0, 3.6),
            row(1.0, 3.0, 120.0, 6.0),
            row(3.0, 1.0, 60.0, 2.4),
            row(3.0, 1.0, 120.0, 3.2),
            row(3.0, 3.0, 60.0, 4.4),
            row(3.0, 3.0, 120.0, 8.0),
        ]
    }

    #[test]
    fn a_row_matching_the_fold_gives_its_value_exactly() {
        let rows = grid();
        for r in &rows {
            assert_eq!(
                table_value(&rows, r.thickness, r.radius, r.angle_deg).unwrap(),
                r.value
            );
        }
        let a = table_allowance(BendTableValues::Allowance, &rows, 3.0, 3.0, -120.0).unwrap();
        assert_eq!(a, 8.0);
    }

    #[test]
    fn between_rows_the_value_is_linear_in_each_key() {
        let rows = grid();
        assert!((table_value(&rows, 1.0, 1.0, 90.0).unwrap() - 2.0).abs() < 1e-12);
        assert!((table_value(&rows, 1.0, 1.5, 60.0).unwrap() - 2.1).abs() < 1e-12);
        assert!((table_value(&rows, 2.0, 1.0, 60.0).unwrap() - 2.0).abs() < 1e-12);
        assert!((table_value(&rows, 2.0, 2.0, 90.0).unwrap() - 3.95).abs() < 1e-12);
    }

    #[test]
    fn a_fold_outside_the_table_is_refused_in_words() {
        let rows = grid();
        assert_eq!(
            table_value(&rows, 4.0, 1.0, 90.0).unwrap_err(),
            "the bend table does not reach a fold of 4 mm sheet with an inside radius of 1 mm \
             bent 90°: its thicknesses run from 1 to 3 mm"
        );
        assert!(table_value(&rows, 1.0, 0.5, 90.0)
            .unwrap_err()
            .ends_with("its inside radii for 1 mm sheet run from 1 to 3 mm"));
        assert!(table_value(&rows, 3.0, 3.0, 150.0).unwrap_err().ends_with(
            "its angles for 3 mm sheet with an inside radius of 3 mm run from 60° to 120°"
        ));
    }

    #[test]
    fn a_table_of_deductions_gives_the_allowance_by_the_setbacks() {
        use std::f64::consts::PI;
        let rows = vec![row(2.0, 0.5, 60.0, 1.0), row(2.0, 0.5, 90.0, 1.5)];
        let a = table_allowance(BendTableValues::Deduction, &rows, 2.0, 0.5, 90.0).unwrap();
        assert!((a - 3.5).abs() < 1e-12, "{a}");
        let a = table_allowance(BendTableValues::Deduction, &rows, 2.0, 0.5, 60.0).unwrap();
        assert!((a - (5.0 * (PI / 6.0).tan() - 1.0)).abs() < 1e-12, "{a}");
        let half = vec![row(2.0, 0.5, 180.0, 1.0)];
        assert!(check_rows(BendTableValues::Deduction, &half)
            .unwrap_err()
            .contains("180°"));
    }

    #[test]
    fn csv_round_trips_and_reads_european_files() {
        let rows = grid();
        let csv = write_csv(BendTableValues::Allowance, &rows);
        let (values, back) = read_csv(&csv).unwrap();
        assert_eq!(values, BendTableValues::Allowance);
        assert_eq!(back, rows);
        let euro = "Thickness;Radius;Angle;Deduction\n2;2;90;3,9\n";
        let (values, back) = read_csv(euro).unwrap();
        assert_eq!(values, BendTableValues::Deduction);
        assert_eq!(back[0].value, 3.9);
        assert!(read_csv("thickness,radius,angle,allowance\n1,1,x,2\n")
            .unwrap_err()
            .contains("line 2"));
    }

    #[test]
    fn the_shipped_tables_follow_din_6935() {
        let steel = BendTablePreset::find("steel").unwrap().rows();
        check_rows(BendTableValues::Allowance, &steel).unwrap();
        // 2 mm sheet, 2 mm radius, 90°: k = 0.65, neutral at 0.65 mm.
        let a = table_value(&steel, 2.0, 2.0, 90.0).unwrap();
        assert!(
            (a - (std::f64::consts::FRAC_PI_2 * 2.65)).abs() < 1e-3,
            "{a}"
        );
        assert_eq!(din6935_k(10.0, 1.0), 1.0);
    }
}

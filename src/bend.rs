// SPDX-License-Identifier: GPL-3.0-only
//! The numbers of one fold: bend allowance, bend deduction, setbacks and the
//! K-factor, by whichever method the shop uses.
//!
//! Every method gives the fold its developed length (the bend allowance); the
//! other figures follow from it. Measured 90° values turn into an effective
//! K-factor the way MitCad's sheet rules do (the neutral radius
//! `allowance / (π/2)` gives `K = (neutral - r) / t`), so they scale to other
//! angles with the same neutral surface.

use crate::table::{self, short, BendTablePreset, BendTableRow, BendTableValues};

/// How a fold's developed length is worked out.
#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    /// The neutral surface `k` of the thickness from the inside (0 to 1).
    KFactor(f64),
    /// A measured bend allowance of a 90° fold; other angles in proportion.
    Allowance90(f64),
    /// A measured bend deduction of a 90° fold.
    Deduction90(f64),
    /// A bend table: a shipped one (by id) or the shop's own rows.
    Table {
        name: String,
        values: BendTableValues,
        rows: Vec<BendTableRow>,
    },
}

impl Method {
    /// A shipped table by id.
    pub fn preset(id: &str) -> Option<Method> {
        BendTablePreset::find(id).map(|p| Method::Table {
            name: p.label.to_string(),
            values: BendTableValues::Allowance,
            rows: p.rows(),
        })
    }

    /// A short name of the method, for notes and the command line.
    pub fn describe(&self) -> String {
        match self {
            Method::KFactor(k) => format!("K-factor {}", short(*k)),
            Method::Allowance90(a) => format!("BA(90°) {} mm", short(*a)),
            Method::Deduction90(d) => format!("BD(90°) {} mm", short(*d)),
            Method::Table { name, .. } => format!("{name} bend table"),
        }
    }
}

/// The figures of one fold. Lengths in mm, the angle in degrees bent (90 for
/// a right angle; the included angle is `180 - angle`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fold {
    pub thickness: f64,
    pub radius: f64,
    pub angle_deg: f64,
    /// Developed length of the bend zone.
    pub allowance: f64,
    /// The effective K-factor (neutral surface at `k t` from the inside).
    pub k_factor: f64,
    /// Outside setback `(r + t) tan(θ/2)`; `None` from 180° on.
    pub outside_setback: Option<f64>,
    /// Inside setback `r tan(θ/2)`; `None` from 180° on.
    pub inside_setback: Option<f64>,
    /// Bend deduction `2 OSSB - BA`; `None` from 180° on.
    pub deduction: Option<f64>,
}

impl Fold {
    pub fn neutral_radius(&self) -> f64 {
        self.radius + self.k_factor * self.thickness
    }
}

/// How near a fold is to a half turn for the setbacks to be undefined, deg.
const HALF_TURN_GAP: f64 = 1e-6;

/// The figures of a fold of `angle_deg` degrees bent (either sign) of sheet
/// `thickness` with inside `radius`, by `method`. Refused in words where
/// the inputs or the method give no sound fold.
pub fn fold(method: &Method, thickness: f64, radius: f64, angle_deg: f64) -> Result<Fold, String> {
    let t = thickness;
    let r = radius;
    let angle = angle_deg.abs();
    if !(t.is_finite() && t > 0.0) {
        return Err("the sheet thickness must be more than 0 mm".into());
    }
    if !(r.is_finite() && r >= 0.0) {
        return Err("the inside radius must be 0 mm or more".into());
    }
    if !(angle.is_finite() && angle > 0.0 && angle < 360.0) {
        return Err(format!(
            "a bend angle of {}° is not a fold: give more than 0° and less than 360°",
            short(angle_deg)
        ));
    }
    let theta = angle.to_radians();
    let quarter = std::f64::consts::FRAC_PI_2;
    let from_90 = |developed: f64, what: &str| -> Result<f64, String> {
        let neutral = developed / quarter;
        if !(developed.is_finite() && neutral > 1e-9) {
            return Err(format!(
                "the {what} gives no bend allowance: a 90° fold of {} mm sheet with an inside \
                 radius of {} mm must develop to more than 0 mm",
                short(t),
                short(r)
            ));
        }
        Ok((neutral - r) / t)
    };
    let (k, allowance) = match method {
        Method::KFactor(k) => {
            if !(k.is_finite() && *k >= 0.0 && *k <= 1.0) {
                return Err(format!(
                    "a K-factor of {} is outside the sheet: give 0 to 1 (0.3 to 0.5 is usual)",
                    short(*k)
                ));
            }
            (*k, theta * (r + k * t))
        }
        Method::Allowance90(a) => {
            let k = from_90(*a, "measured bend allowance")?;
            (k, theta * (r + k * t))
        }
        Method::Deduction90(d) => {
            let k = from_90(2.0 * (r + t) - d, "measured bend deduction")?;
            (k, theta * (r + k * t))
        }
        Method::Table { values, rows, .. } => {
            let developed = table::table_allowance(*values, rows, t, r, angle)?;
            if !(developed.is_finite() && developed > 1e-9) {
                return Err(format!(
                    "the bend table gives no bend allowance for a fold of {} mm sheet with an \
                     inside radius of {} mm bent {}°",
                    short(t),
                    short(r),
                    short(angle)
                ));
            }
            ((developed / theta - r) / t, developed)
        }
    };
    let (outside_setback, inside_setback, deduction) = if angle < 180.0 - HALF_TURN_GAP {
        let half = (theta / 2.0).tan();
        let ossb = (r + t) * half;
        (Some(ossb), Some(r * half), Some(2.0 * ossb - allowance))
    } else {
        (None, None, None)
    };
    Ok(Fold {
        thickness: t,
        radius: r,
        angle_deg: angle,
        allowance,
        k_factor: k,
        outside_setback,
        inside_setback,
        deduction,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn k_factor_fold_of_a_right_angle() {
        // 2 mm sheet, R2, K 0.33: BA = π/2 (2 + 0.66) = 4.17832
        let f = fold(&Method::KFactor(0.33), 2.0, 2.0, 90.0).unwrap();
        assert!(close(f.allowance, std::f64::consts::FRAC_PI_2 * 2.66));
        assert!(close(f.outside_setback.unwrap(), 4.0));
        assert!(close(f.inside_setback.unwrap(), 2.0));
        assert!(close(f.deduction.unwrap(), 8.0 - f.allowance));
    }

    #[test]
    fn measured_values_agree_with_the_k_factor_they_imply() {
        let by_k = fold(&Method::KFactor(0.4), 1.5, 1.0, 90.0).unwrap();
        let by_ba = fold(&Method::Allowance90(by_k.allowance), 1.5, 1.0, 135.0).unwrap();
        let by_bd = fold(
            &Method::Deduction90(by_k.deduction.unwrap()),
            1.5,
            1.0,
            135.0,
        )
        .unwrap();
        let by_k135 = fold(&Method::KFactor(0.4), 1.5, 1.0, 135.0).unwrap();
        assert!(close(by_ba.allowance, by_k135.allowance));
        assert!(close(by_bd.allowance, by_k135.allowance));
        assert!(close(by_bd.k_factor, 0.4));
    }

    #[test]
    fn a_hem_has_an_allowance_but_no_setback() {
        let f = fold(&Method::KFactor(0.44), 1.0, 0.5, 180.0).unwrap();
        assert!(f.deduction.is_none() && f.outside_setback.is_none());
        assert!(close(f.allowance, std::f64::consts::PI * 0.94));
    }

    #[test]
    fn bad_inputs_are_refused_in_words() {
        assert!(fold(&Method::KFactor(1.5), 1.0, 1.0, 90.0)
            .unwrap_err()
            .contains("K-factor"));
        assert!(fold(&Method::KFactor(0.4), 0.0, 1.0, 90.0)
            .unwrap_err()
            .contains("thickness"));
        assert!(fold(&Method::Deduction90(50.0), 1.0, 1.0, 90.0)
            .unwrap_err()
            .contains("deduction"));
    }

    #[test]
    fn a_shipped_table_gives_the_din_figure() {
        let m = Method::preset("stainless_steel").unwrap();
        let f = fold(&m, 1.5, 1.5, 90.0).unwrap();
        // r/t = 1: k_DIN 0.65, K 0.325.
        assert!((f.k_factor - 0.325).abs() < 1e-3, "{}", f.k_factor);
    }
}

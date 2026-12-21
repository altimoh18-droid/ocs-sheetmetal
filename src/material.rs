// SPDX-License-Identifier: GPL-3.0-only
//! The sheet materials: their density, for the blank's weight, and the
//! smallest inside radius published for them, for a warning before a bend
//! cracks. How a bend develops is chosen apart from the material.

use crate::table::short;

/// The smallest inside radius of a 90° cold bend. Each row reaches up to its
/// thickness (mm); sheet thicker than the last row has no published value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
    /// None published that this plugin knows of.
    Unknown,
    /// As a multiple of the thickness.
    Times(&'static [(f64, f64)], &'static str),
    /// In millimetres, for sheet thicker than 1 mm.
    Millimetres(&'static [(f64, f64)], &'static str),
}

use Limit::{Millimetres, Times, Unknown};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// The name it is saved under; never change one.
    pub id: &'static str,
    pub label: &'static str,
    /// kg per dm³ (g per cm³), nominal.
    pub density: f64,
    pub limit: Limit,
}

const fn m(id: &'static str, label: &'static str, density: f64, limit: Limit) -> Material {
    Material {
        id,
        label,
        density,
        limit,
    }
}

/// A row of the Aluminum Association's table of recommended minimum radii for
/// 90° cold bends, whose columns are 1/64 to 1/2 inch sheet.
macro_rules! aa {
    ($a:expr, $b:expr, $c:expr, $d:expr, $e:expr, $f:expr, $g:expr, $h:expr) => {
        Times(
            &[
                (0.4, $a),
                (0.8, $b),
                (1.6, $c),
                (3.2, $d),
                (4.8, $e),
                (6.4, $f),
                (9.6, $g),
                (12.7, $h),
            ],
            "Aluminum Association",
        )
    };
}

/// Up to 3 mm, up to 6 mm and above, as mills publish EN 10149-2 steels.
macro_rules! mc {
    ($a:expr, $b:expr, $c:expr) => {
        Times(&[(3.0, $a), (6.0, $b), (12.0, $c)], "mill data, EN 10149-2")
    };
}

/// EN 10025-2 table 12, parallel to the rolling direction (the larger radii).
macro_rules! en10025 {
    ($($r:expr),+) => {
        Millimetres(&en10025_rows([$($r),+]), "EN 10025-2, along the grain")
    };
}

const fn en10025_rows(r: [f64; 10]) -> [(f64, f64); 10] {
    [
        (1.5, r[0]),
        (2.5, r[1]),
        (3.0, r[2]),
        (4.0, r[3]),
        (5.0, r[4]),
        (6.0, r[5]),
        (7.0, r[6]),
        (8.0, r[7]),
        (10.0, r[8]),
        (12.0, r[9]),
    ]
}

const S235: Limit = en10025!(1.6, 2.5, 3.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 25.0);
const S275: Limit = en10025!(2.0, 3.0, 4.0, 6.0, 10.0, 12.0, 16.0, 20.0, 25.0, 32.0);
const S355: Limit = en10025!(2.5, 4.0, 5.0, 8.0, 10.0, 12.0, 16.0, 20.0, 25.0, 32.0);
const SHOP: &str = "sheet fabricator data";
const GUIDES: &str = "published guides differ, 2 to 4 × the thickness";
const WEAR: &str = "published guides give 3 to 5 × the thickness";

/// The materials in the order the dialogs list them.
pub static MATERIALS: &[Material] = &[
    m("steel", "Steel (mild)", 7.85, Unknown),
    m("dc01", "Steel DC01 (cold rolled)", 7.85, Unknown),
    m("dc04", "Steel DC04 (deep drawing)", 7.85, Unknown),
    m("s235", "Steel S235JR", 7.85, S235),
    m("s275", "Steel S275JR", 7.85, S275),
    m("s355", "Steel S355JR", 7.85, S355),
    m("a36", "Steel ASTM A36", 7.85, Unknown),
    m("s355mc", "Steel S355MC", 7.85, mc!(0.25, 0.5, 1.0)),
    m("s420mc", "Steel S420MC", 7.85, mc!(0.5, 1.0, 1.5)),
    m("s500mc", "Steel S500MC", 7.85, mc!(1.0, 1.5, 2.0)),
    m("s700mc", "Steel S700MC", 7.85, mc!(1.5, 2.0, 2.5)),
    m("galvanised", "Galvanised steel", 7.85, Unknown),
    m("dx51d", "Galvanised steel DX51D (GI)", 7.85, Unknown),
    m("secc", "Electro-galvanised steel SECC (EG)", 7.85, Unknown),
    m("corten", "Weathering steel (Corten)", 7.85, Unknown),
    m(
        "hardox400",
        "Wear plate Hardox 400",
        7.85,
        Times(&[(12.0, 5.0)], WEAR),
    ),
    m(
        "hardox450",
        "Wear plate Hardox 450",
        7.85,
        Times(&[(12.0, 5.0)], WEAR),
    ),
    m("ss201", "Stainless steel 201", 7.8, Unknown),
    m("ss304", "Stainless steel 304", 7.9, Unknown),
    m("ss304l", "Stainless steel 304L", 7.9, Unknown),
    m("ss310s", "Stainless steel 310S", 7.9, Unknown),
    m("ss316", "Stainless steel 316", 8.0, Unknown),
    m("ss316l", "Stainless steel 316L", 8.0, Unknown),
    m("ss321", "Stainless steel 321", 7.9, Unknown),
    m("ss409", "Stainless steel 409", 7.7, Unknown),
    m("ss430", "Stainless steel 430", 7.7, Unknown),
    m("ss2205", "Stainless steel duplex 2205", 7.8, Unknown),
    m("aluminium", "Aluminium (general)", 2.7, Unknown),
    m("al1050_h14", "Aluminium 1050-H14", 2.71, Unknown),
    m(
        "al1100_o",
        "Aluminium 1100-O",
        2.71,
        aa!(0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.5),
    ),
    m(
        "al1100_h14",
        "Aluminium 1100-H14",
        2.71,
        aa!(0.0, 0.0, 0.0, 1.0, 1.0, 1.5, 2.0, 2.5),
    ),
    m(
        "al2024_t3",
        "Aluminium 2024-T3",
        2.78,
        aa!(2.5, 3.0, 4.0, 5.0, 5.0, 6.0, 7.0, 7.5),
    ),
    m(
        "al3003_o",
        "Aluminium 3003-O",
        2.73,
        aa!(0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.5),
    ),
    m(
        "al3003_h14",
        "Aluminium 3003-H14",
        2.73,
        aa!(0.0, 0.0, 0.0, 1.0, 1.0, 1.5, 2.0, 2.5),
    ),
    m("al3105_h14", "Aluminium 3105-H14", 2.72, Unknown),
    m("al5005_h34", "Aluminium 5005-H34", 2.7, Unknown),
    m(
        "al5052_o",
        "Aluminium 5052-O",
        2.68,
        aa!(0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.5, 1.5),
    ),
    m(
        "al5052_h32",
        "Aluminium 5052-H32",
        2.68,
        aa!(0.0, 0.0, 1.0, 1.5, 1.5, 1.5, 1.5, 2.0),
    ),
    m(
        "al5052_h34",
        "Aluminium 5052-H34",
        2.68,
        aa!(0.0, 1.0, 1.5, 2.0, 2.0, 2.5, 2.5, 3.0),
    ),
    m(
        "al5083_h111",
        "Aluminium 5083-H111",
        2.66,
        Times(&[(6.0, 1.0)], SHOP),
    ),
    m(
        "al5086_h32",
        "Aluminium 5086-H32",
        2.66,
        aa!(0.0, 0.5, 1.0, 1.5, 1.5, 2.0, 2.5, 3.0),
    ),
    m(
        "al5754_h111",
        "Aluminium 5754-H111",
        2.67,
        Times(&[(10.0, 1.0)], SHOP),
    ),
    m(
        "al5754_h22",
        "Aluminium 5754-H22",
        2.67,
        Times(&[(5.0, 1.5)], SHOP),
    ),
    m(
        "al6061_o",
        "Aluminium 6061-O",
        2.7,
        aa!(0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.5, 2.0),
    ),
    m(
        "al6061_t4",
        "Aluminium 6061-T4",
        2.7,
        aa!(0.0, 0.0, 1.0, 1.5, 2.5, 3.0, 3.5, 4.0),
    ),
    m(
        "al6061_t6",
        "Aluminium 6061-T6",
        2.7,
        aa!(1.0, 1.0, 1.5, 2.5, 3.0, 3.5, 4.5, 5.0),
    ),
    m(
        "al6063_t5",
        "Aluminium 6063-T5",
        2.69,
        Times(
            &[(0.8, 1.0), (1.6, 1.5), (3.2, 2.0), (6.4, 3.0)],
            "supplier data",
        ),
    ),
    m(
        "al6063_t6",
        "Aluminium 6063-T6",
        2.69,
        Times(&[(12.0, 3.0)], GUIDES),
    ),
    m(
        "al6082_t6",
        "Aluminium 6082-T6",
        2.7,
        Times(&[(10.0, 3.0)], SHOP),
    ),
    m(
        "al7075_t6",
        "Aluminium 7075-T6",
        2.81,
        aa!(3.0, 4.0, 5.0, 6.0, 6.0, 8.0, 9.0, 9.5),
    ),
    m("brass", "Brass", 8.5, Unknown),
    m("copper", "Copper", 8.9, Unknown),
];

/// The place of a material in [`MATERIALS`].
pub fn find(id: &str) -> Option<usize> {
    MATERIALS.iter().position(|m| m.id == id)
}

impl Material {
    /// The smallest inside radius published for sheet `t` thick, mm, and who
    /// published it.
    pub fn least_radius(&self, t: f64) -> Option<(f64, &'static str)> {
        let row = |rows: &[(f64, f64)]| rows.iter().find(|r| t <= r.0 + 1e-6).map(|r| r.1);
        match self.limit {
            Unknown => None,
            Times(rows, source) => row(rows).map(|k| (k * t, source)),
            Millimetres(rows, source) if t > 1.0 => row(rows).map(|r| (r, source)),
            Millimetres(..) => None,
        }
    }

    /// What to say when sheet `t` thick is bent to an inside radius of `r`
    /// and may crack.
    pub fn warning(&self, t: f64, r: f64) -> Option<String> {
        if !(t.is_finite() && r.is_finite() && t > 0.0) {
            return None;
        }
        match self.least_radius(t) {
            Some((least, source)) => (r < least - 1e-6).then(|| {
                format!(
                    "R{} may crack {} mm {}: the smallest inside radius advised is {} mm \
                     ({source})",
                    short(r),
                    short(t),
                    self.label,
                    short(least)
                )
            }),
            None => (r < t * 0.5)
                .then(|| "a radius under half the thickness may crack the outside".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(id: &str) -> &'static Material {
        &MATERIALS[find(id).unwrap()]
    }

    #[test]
    fn the_list_is_sound() {
        for (i, a) in MATERIALS.iter().enumerate() {
            assert_eq!(find(a.id), Some(i), "{} twice", a.id);
            assert!(MATERIALS[..i].iter().all(|b| b.label != a.label));
            assert!((2.6..9.0).contains(&a.density), "{}", a.label);
            if let Times(rows, _) | Millimetres(rows, _) = a.limit {
                assert!(rows.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 <= w[1].1));
            }
        }
    }

    #[test]
    fn tight_bends_are_warned_of() {
        // 6061-T6, 3 mm: the 1/8 inch column, 2.5 t.
        assert_eq!(of("al6061_t6").least_radius(3.0).unwrap().0, 7.5);
        assert!(of("al6063_t6").warning(2.0, 2.0).unwrap().contains("6 mm"));
        assert_eq!(of("al6063_t6").warning(2.0, 6.0), None);
        // Soft sheet folds sharp.
        assert_eq!(of("al3003_h14").warning(1.5, 0.0), None);
        // EN 10025-2 gives millimetres.
        assert_eq!(of("s235").least_radius(2.0).unwrap().0, 2.5);
        assert_eq!(of("s355").least_radius(6.0).unwrap().0, 12.0);
        assert_eq!(of("s235").least_radius(1.0), None);
        // Without a published value the rule of thumb speaks.
        assert!(of("ss304").warning(2.0, 0.5).unwrap().contains("half"));
        assert_eq!(of("steel").warning(2.0, 2.0), None);
    }
}

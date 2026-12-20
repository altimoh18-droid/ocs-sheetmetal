// SPDX-License-Identifier: GPL-3.0-only
//! The shop's sheet settings, remembered between sessions in the user's
//! Open CAD Studio config folder, and read back from the plugin's dialogs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use ocs_plugin_api::dialog::DialogValue;

use crate::bend::Method;
use crate::profile::{Reference, Sheet};
use crate::table::{self, short};

/// The ways to give a fold's allowance, in the order the dialogs list them.
pub const METHODS: [&str; 7] = [
    "Steel (mild): DIN 6935 table",
    "Stainless steel: DIN 6935 table",
    "Aluminium: DIN 6935 table",
    "K-factor",
    "Measured bend allowance (90°)",
    "Measured bend deduction (90°)",
    "My bend table (CSV file)",
];
const PRESET_IDS: [&str; 3] = ["steel", "stainless_steel", "aluminium"];
pub const M_KFACTOR: usize = 3;
pub const M_ALLOWANCE: usize = 4;
pub const M_DEDUCTION: usize = 5;
pub const M_TABLE: usize = 6;

/// What the user last chose.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub method: usize,
    pub k: f64,
    pub measured: f64,
    pub table_path: String,
    pub thickness: f64,
    pub radius: f64,
    pub reference: Reference,
    /// The blank's width: the length of the bend lines.
    pub width: f64,
    pub notes: bool,
    pub tangents: bool,
    /// The bend calculator's angle and whether it is the included angle.
    pub angle: f64,
    pub included: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            method: 0,
            k: 0.33,
            measured: 0.0,
            table_path: String::new(),
            thickness: 2.0,
            radius: 2.0,
            reference: Reference::Outside,
            width: 100.0,
            notes: true,
            tangents: false,
            angle: 90.0,
            included: false,
        }
    }
}

impl Settings {
    /// The method the settings name, with a CSV table read from its file.
    pub fn method(&self) -> Result<Method, String> {
        match self.method {
            i if i < PRESET_IDS.len() => {
                Ok(Method::preset(PRESET_IDS[i]).expect("shipped table ids are known"))
            }
            M_KFACTOR => Ok(Method::KFactor(self.k)),
            M_ALLOWANCE => Ok(Method::Allowance90(self.measured)),
            M_DEDUCTION => Ok(Method::Deduction90(self.measured)),
            _ => {
                let path = self.table_path.trim();
                if path.is_empty() {
                    return Err("choose your bend table's CSV file".into());
                }
                let text = std::fs::read_to_string(path)
                    .map_err(|e| format!("the bend table file cannot be read: {e}"))?;
                let (values, rows) = table::read_csv(&text)?;
                let name = std::path::Path::new(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "My".into());
                Ok(Method::Table { name, values, rows })
            }
        }
    }

    pub fn sheet(&self) -> Result<Sheet, String> {
        Ok(Sheet {
            thickness: self.thickness,
            radius: self.radius,
            method: self.method()?,
            reference: self.reference,
        })
    }

    /// The bend angle the calculator works with (degrees bent).
    pub fn bend_angle(&self) -> f64 {
        if self.included {
            180.0 - self.angle
        } else {
            self.angle
        }
    }

    /// Take the values of an open or submitted dialog; controls the dialog
    /// does not have keep their settings.
    pub fn read(&mut self, values: &HashMap<String, DialogValue>) {
        let number = |id: &str| -> Option<f64> {
            match values.get(id)? {
                DialogValue::Number(n) => Some(*n),
                DialogValue::Text(t) => t.trim().replace(',', ".").parse().ok(),
                _ => None,
            }
        };
        let choice = |id: &str| match values.get(id) {
            Some(DialogValue::Choice { index, .. }) => Some(*index),
            _ => None,
        };
        let flag = |id: &str| match values.get(id) {
            Some(DialogValue::Bool(b)) => Some(*b),
            _ => None,
        };
        if let Some(i) = choice("method") {
            self.method = i.min(METHODS.len() - 1);
        }
        // An unfinished number (a lone "-" or ".") keeps NaN so the result
        // line can say which field to finish.
        let set = |id: &str, slot: &mut f64| {
            if values.contains_key(id) {
                *slot = number(id).unwrap_or(f64::NAN);
            }
        };
        set("k", &mut self.k);
        set("measured", &mut self.measured);
        set("thickness", &mut self.thickness);
        set("radius", &mut self.radius);
        set("width", &mut self.width);
        set("angle", &mut self.angle);
        if let Some(DialogValue::FilePath(p) | DialogValue::Text(p)) = values.get("table") {
            self.table_path = p.clone();
        }
        if let Some(i) = choice("reference") {
            self.reference = Reference::ALL[i.min(2)];
        }
        if let Some(i) = choice("angle_kind") {
            self.included = i == 1;
        }
        if let Some(b) = flag("notes") {
            self.notes = b;
        }
        if let Some(b) = flag("tangents") {
            self.tangents = b;
        }
    }

    /// A short line naming the sheet, for notes and the command line.
    pub fn describe(&self) -> String {
        let method = match self.method() {
            Ok(m) => m.describe(),
            Err(_) => METHODS[self.method].to_string(),
        };
        format!(
            "t {} mm, R {} mm, {}",
            short(self.thickness),
            short(self.radius),
            method
        )
    }

    fn to_text(&self) -> String {
        format!(
            "method={}\nk={}\nmeasured={}\ntable={}\nthickness={}\nradius={}\nreference={}\n\
             width={}\nnotes={}\ntangents={}\nangle={}\nincluded={}\n",
            self.method,
            self.k,
            self.measured,
            self.table_path,
            self.thickness,
            self.radius,
            self.reference.key(),
            self.width,
            self.notes,
            self.tangents,
            self.angle,
            self.included
        )
    }

    fn from_text(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let num = |slot: &mut f64| {
                if let Ok(v) = value.trim().parse::<f64>() {
                    if v.is_finite() {
                        *slot = v;
                    }
                }
            };
            match key.trim() {
                "method" => {
                    if let Ok(v) = value.trim().parse::<usize>() {
                        s.method = v.min(METHODS.len() - 1);
                    }
                }
                "k" => num(&mut s.k),
                "measured" => num(&mut s.measured),
                "table" => s.table_path = value.to_string(),
                "thickness" => num(&mut s.thickness),
                "radius" => num(&mut s.radius),
                "reference" => {
                    s.reference = Reference::from_key(value.trim()).unwrap_or_default();
                }
                "width" => num(&mut s.width),
                "notes" => s.notes = value.trim() == "true",
                "tangents" => s.tangents = value.trim() == "true",
                "angle" => num(&mut s.angle),
                "included" => s.included = value.trim() == "true",
                _ => {}
            }
        }
        s
    }
}

/// The user's config folder for this plugin.
fn settings_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(
        base.join("OpenCADStudio")
            .join("plugins")
            .join("opencad.sheetmetal")
            .join("settings.txt"),
    )
}

static CURRENT: Mutex<Option<Settings>> = Mutex::new(None);

/// The current settings: the last ones used this session, else the saved ones.
pub fn current() -> Settings {
    let mut guard = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(|| {
            settings_file()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map(|t| Settings::from_text(&t))
                .unwrap_or_default()
        })
        .clone()
}

/// Keep settings for this session and the next ones. Settings with an
/// unfinished number are not saved.
pub fn remember(settings: &Settings) {
    let finite = [
        settings.k,
        settings.measured,
        settings.thickness,
        settings.radius,
        settings.width,
        settings.angle,
    ]
    .iter()
    .all(|v| v.is_finite());
    if !finite {
        return;
    }
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings.clone());
    if let Some(path) = settings_file() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, settings.to_text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_as_text() {
        let s = Settings {
            method: M_TABLE,
            table_path: "C:\\Shop\\press brake.csv".into(),
            reference: Reference::Centre,
            included: true,
            ..Settings::default()
        };
        assert_eq!(Settings::from_text(&s.to_text()), s);
    }

    #[test]
    fn dialog_values_are_read() {
        let mut s = Settings::default();
        let mut v = HashMap::new();
        v.insert("thickness".to_string(), DialogValue::Text("1,5".into()));
        v.insert(
            "method".to_string(),
            DialogValue::Choice {
                index: M_KFACTOR,
                text: METHODS[M_KFACTOR].into(),
            },
        );
        v.insert("k".to_string(), DialogValue::Text("-".into()));
        s.read(&v);
        assert_eq!(s.thickness, 1.5);
        assert_eq!(s.method, M_KFACTOR);
        assert!(s.k.is_nan());
        assert_eq!(s.radius, 2.0);
    }
}

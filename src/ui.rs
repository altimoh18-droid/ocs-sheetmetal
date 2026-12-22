// SPDX-License-Identifier: GPL-3.0-only
//! The plugin's dialogs and interactive commands.

use std::collections::HashMap;
use std::sync::Mutex;

use ocs_plugin_api::dialog::{
    DialogActionResponse, DialogControl, DialogDef, DialogEvent, DialogResponse, DialogRow,
    DialogValue, TextStyle,
};
use ocs_plugin_api::host::{CommandStep, Handle, InteractiveCommand, PreviewWire};

use crate::bend::fold;
use crate::draw;
use crate::material::MATERIALS;
use crate::profile::{develop, FlatPattern, Reference, Vertex};
use crate::relief::{relieve, Shape};
use crate::settings::{self, Settings, METHODS, M_ALLOWANCE, M_DEDUCTION, M_KFACTOR, M_TABLE};
use crate::solid::Solid;
use crate::table::short;
use crate::unfold::{unfold, Blank};

/// The solid picked for SM_UNFOLD, handed from the pick to the next dispatch.
pub static PENDING_SOLID: Mutex<Option<Handle>> = Mutex::new(None);

/// The entity picked for SM_FLAT, handed from the pick to the next dispatch.
pub static PENDING_PROFILE: Mutex<Option<Handle>> = Mutex::new(None);

// ── Controls ────────────────────────────────────────────────────────────────

fn number(id: &str, label: &str, value: f64, min: Option<f64>, step: f64) -> DialogControl {
    DialogControl::Number {
        id: id.into(),
        label: label.into(),
        default: if value.is_finite() { value } else { 0.0 },
        min,
        max: None,
        step: Some(step),
    }
}

fn heading(text: &str) -> DialogRow {
    DialogRow::single(DialogControl::StyledText {
        text: text.into(),
        style: TextStyle::Heading,
        align_h: None,
    })
}

fn label(id: &str, text: String) -> DialogRow {
    DialogRow::single(DialogControl::Label {
        id: id.into(),
        text,
        align_h: None,
    })
}

/// The sheet's rows: how bends are worked out, thickness and radius.
fn sheet_rows(s: &Settings) -> Vec<DialogRow> {
    vec![
        heading("Sheet"),
        DialogRow::single(DialogControl::Choice {
            id: "material".into(),
            label: "Material".into(),
            options: MATERIALS.iter().map(|m| m.label.to_string()).collect(),
            default_index: s.material,
        }),
        DialogRow::single(DialogControl::Choice {
            id: "method".into(),
            label: "Bend method".into(),
            options: METHODS.iter().map(|m| m.to_string()).collect(),
            default_index: s.method,
        }),
        DialogRow::single(number(
            "thickness",
            "Thickness (mm)",
            s.thickness,
            Some(0.0),
            0.1,
        )),
        DialogRow::single(number(
            "radius",
            "Inside bend radius (mm)",
            s.radius,
            Some(0.0),
            0.5,
        )),
        DialogRow::single(number("k", "K-factor (0 to 1)", s.k, Some(0.0), 0.01)),
        DialogRow::single(number(
            "measured",
            "Measured value for a 90° bend (mm)",
            s.measured,
            Some(0.0),
            0.01,
        )),
        DialogRow::single(DialogControl::FilePicker {
            id: "table".into(),
            label: "Bend table file".into(),
            default_path: s.table_path.clone(),
            filter_name: "Bend table (CSV)".into(),
            extensions: vec!["csv".into(), "txt".into()],
            save: false,
        }),
    ]
}

/// Which of the method's own fields are on.
fn method_fields(method: usize) -> [(&'static str, bool); 3] {
    [
        ("k", method == M_KFACTOR),
        ("measured", method == M_ALLOWANCE || method == M_DEDUCTION),
        ("table", method == M_TABLE),
    ]
}

fn with_sheet_extras(mut dialog: DialogDef, s: &Settings) -> DialogDef {
    for (id, on) in method_fields(s.method) {
        if !on {
            dialog.disabled.push(id.into());
        }
    }
    dialog
        .placeholders
        .insert("table".into(), "Choose a CSV file…".into());
    let tips = [
        (
            "material",
            "Gives the blank's weight and warns when the inside radius is smaller than is \
             published for this grade and thickness.",
        ),
        (
            "method",
            "The DIN 6935 table gives starting values for air bending. For exact blanks, \
             measure a test bend on your own press brake and use a measured value or your own \
             table.",
        ),
        (
            "radius",
            "The inside radius of the bend. Air bending gives about the die opening ÷ 6 to ÷ 8.",
        ),
        (
            "k",
            "Where the neutral surface lies, as a share of the thickness from the inside. \
             0.33 to 0.45 is usual for air bending.",
        ),
        (
            "measured",
            "From a test piece bent 90°: the bend allowance (developed length of the bend) or \
             the bend deduction (sum of outside legs less the flat length).",
        ),
        (
            "table",
            "Columns: thickness, radius, angle and allowance or deduction. Use SM_TABLE to \
             write a table to start from.",
        ),
    ];
    for (id, tip) in tips {
        dialog.tooltips.insert(id.into(), tip.into());
    }
    dialog
}

/// The values of a dialog with grouped fields flattened, the event's own
/// value on top (it may be newer than the snapshot).
fn values_of(event: &DialogEvent) -> HashMap<String, DialogValue> {
    fn flatten(into: &mut HashMap<String, DialogValue>, map: &HashMap<String, DialogValue>) {
        for (k, v) in map {
            match v {
                DialogValue::Fields(inner) => flatten(into, inner),
                other => {
                    into.insert(k.clone(), other.clone());
                }
            }
        }
    }
    let mut out = HashMap::new();
    flatten(&mut out, &event.current_values);
    if let Some(v) = &event.value {
        if !event.control_id.is_empty() && !matches!(v, DialogValue::Fields(_)) {
            out.insert(event.control_id.clone(), v.clone());
        }
    }
    out
}

fn text(value: String) -> DialogValue {
    DialogValue::Text(value)
}

fn enabled_updates(s: &Settings, out: &mut HashMap<String, DialogValue>) {
    for (id, on) in method_fields(s.method) {
        out.insert(id.into(), DialogValue::Enabled(on));
    }
}

/// Which number is unfinished, if one is.
fn unfinished(s: &Settings, with_width: bool, with_angle: bool) -> Option<&'static str> {
    if !s.thickness.is_finite() {
        return Some("thickness");
    }
    if !s.radius.is_finite() {
        return Some("inside radius");
    }
    if s.method == M_KFACTOR && !s.k.is_finite() {
        return Some("K-factor");
    }
    if (s.method == M_ALLOWANCE || s.method == M_DEDUCTION) && !s.measured.is_finite() {
        return Some("measured value");
    }
    if !s.relief.width.is_finite() || !s.relief.depth.is_finite() {
        return Some("relief cut's width and depth");
    }
    if with_width && !s.width.is_finite() {
        return Some("blank width");
    }
    if with_angle && !s.angle.is_finite() {
        return Some("angle");
    }
    None
}

fn check(message: &str) -> String {
    let mut m = message.to_string();
    if let Some(first) = m.get(0..1) {
        m.replace_range(0..1, &first.to_uppercase());
    }
    format!("⚠ {m}")
}

// ── Bend calculator ─────────────────────────────────────────────────────────

const CALC_LABELS: [&str; 6] = ["r_ba", "r_bd", "r_ossb", "r_isb", "r_k", "r_note"];

fn calc_results(s: &Settings) -> [String; 6] {
    let blank = || String::from("—");
    if let Some(what) = unfinished(s, false, true) {
        return [
            blank(),
            blank(),
            blank(),
            blank(),
            blank(),
            check(&format!("enter the {what}")),
        ];
    }
    let result = s
        .method()
        .and_then(|m| fold(&m, s.thickness, s.radius, s.bend_angle()));
    match result {
        Ok(f) => {
            let none = "— (none from 180°)".to_string();
            let mut note = format!(
                "Bent {}° (included angle {}°), neutral radius {} mm.",
                short(f.angle_deg),
                short(180.0 - f.angle_deg),
                short(f.neutral_radius())
            );
            if let Some(w) = s.material().warning(f.thickness, f.radius) {
                note.push_str(&format!("\n{}", check(&w)));
            }
            [
                format!("Bend allowance (BA): {} mm", short(f.allowance)),
                format!(
                    "Bend deduction (BD): {}",
                    f.deduction
                        .map(|d| format!("{} mm", short(d)))
                        .unwrap_or(none.clone())
                ),
                format!(
                    "Outside setback (OSSB): {}",
                    f.outside_setback
                        .map(|d| format!("{} mm", short(d)))
                        .unwrap_or(none.clone())
                ),
                format!(
                    "Inside setback (ISB): {}",
                    f.inside_setback
                        .map(|d| format!("{} mm", short(d)))
                        .unwrap_or(none)
                ),
                format!("K-factor: {}", short(f.k_factor)),
                note,
            ]
        }
        Err(e) => [blank(), blank(), blank(), blank(), blank(), check(&e)],
    }
}

pub fn calc_dialog(s: &Settings) -> DialogDef {
    let results = calc_results(s);
    let mut dialog = DialogDef::new("Sheet Metal: Bend Calculator")
        .submit_label("Done")
        .cancel_label("Close")
        .width(460.0);
    for row in sheet_rows(s) {
        dialog = dialog.with_row(row);
    }
    dialog = dialog
        .with_row(heading("Bend"))
        .with_row(DialogRow::single(number(
            "angle",
            "Angle (°)",
            s.angle,
            Some(0.0),
            1.0,
        )))
        .with_row(DialogRow::single(DialogControl::RadioGroup {
            id: "angle_kind".into(),
            label: "The angle is the".into(),
            options: vec![
                "Bend angle (90 = right angle)".into(),
                "Included angle (opening between flanges)".into(),
            ],
            default_index: usize::from(s.included),
            horizontal: false,
        }))
        .with_row(heading("Result"));
    for (id, value) in CALC_LABELS.iter().zip(results) {
        dialog = dialog.with_row(label(id, value));
    }
    with_sheet_extras(dialog, s)
}

/// SM_BENDCALC: the calculator, its figures following every change.
pub struct BendCalc {
    settings: Settings,
    open: bool,
}

impl Default for BendCalc {
    fn default() -> Self {
        Self::new()
    }
}

impl BendCalc {
    pub fn new() -> Self {
        BendCalc {
            settings: settings::current(),
            open: true,
        }
    }
}

impl InteractiveCommand for BendCalc {
    fn prompt(&self) -> String {
        "Bend calculator (Esc to close)".into()
    }
    fn on_point(&mut self, _pt: [f64; 3]) -> CommandStep {
        CommandStep::NeedPoint
    }
    fn on_enter(&mut self) -> CommandStep {
        CommandStep::Done
    }
    fn modal_dialog(&self) -> Option<DialogDef> {
        self.open.then(|| calc_dialog(&self.settings))
    }
    fn on_dialog_action(&mut self, event: DialogEvent) -> DialogActionResponse {
        self.settings.read(&values_of(&event));
        let mut out = HashMap::new();
        enabled_updates(&self.settings, &mut out);
        for (id, value) in CALC_LABELS.iter().zip(calc_results(&self.settings)) {
            out.insert(id.to_string(), text(value));
        }
        DialogActionResponse::UpdateValues(out)
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CommandStep {
        self.open = false;
        if let DialogResponse::Submitted(values) = response {
            self.settings.read(&values);
            settings::remember(&self.settings);
        }
        CommandStep::Done
    }
}

// ── Flat pattern ────────────────────────────────────────────────────────────

/// The flat pattern of the settings, or the reason there is none.
fn flat_of(vertices: &[Vertex], closed: bool, s: &Settings) -> Result<FlatPattern, String> {
    if let Some(what) = unfinished(s, true, false) {
        return Err(format!("enter the {what}"));
    }
    if s.width <= 0.0 {
        return Err("the blank width must be more than 0 mm".into());
    }
    develop(vertices, closed, &s.sheet()?)
}

const FLAT_LABELS: [&str; 3] = ["r_flat", "r_finished", "r_detail"];

/// The warnings for the radii of a part's bends, each once.
fn radius_warnings(s: &Settings, t: f64, radii: impl Iterator<Item = f64>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in radii.filter_map(|r| s.material().warning(t, r)) {
        let w = check(&w);
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn flat_results(vertices: &[Vertex], closed: bool, s: &Settings) -> [String; 3] {
    match flat_of(vertices, closed, s) {
        Ok(flat) => {
            let flanges: Vec<String> = flat.flanges.iter().map(|f| short(*f)).collect();
            let mut bends = if flat.bends.is_empty() {
                "No bends: the profile is straight.".to_string()
            } else {
                let list: Vec<String> = flat
                    .bends
                    .iter()
                    .map(|b| {
                        format!(
                            "{} {}°",
                            if b.up { "UP" } else { "DN" },
                            short(b.fold.angle_deg)
                        )
                    })
                    .collect();
                let mut bas: Vec<String> =
                    flat.bends.iter().map(|b| short(b.fold.allowance)).collect();
                bas.dedup();
                format!(
                    "Flanges {} mm; bends {}; bend allowance {} mm.",
                    flanges.join(" + "),
                    list.join(", "),
                    bas.join(" / ")
                )
            };
            let radii = flat.bends.iter().map(|b| b.fold.radius);
            for w in radius_warnings(s, s.thickness, radii) {
                bends.push_str(&format!("\n{w}"));
            }
            [
                format!(
                    "Flat blank: {} × {} mm{}",
                    short(flat.length),
                    short(s.width),
                    s.weight(flat.length * s.width)
                        .map(|kg| format!(", {} kg", short(kg)))
                        .unwrap_or_default()
                ),
                flat.finished_text(s.width, "×")
                    .map(|sizes| format!("Finished part: {sizes}"))
                    .unwrap_or_default(),
                bends,
            ]
        }
        Err(e) => ["Flat blank: —".to_string(), String::new(), check(&e)],
    }
}

pub fn flat_dialog(vertices: &[Vertex], closed: bool, about: &str, s: &Settings) -> DialogDef {
    let mut dialog = DialogDef::new("Sheet Metal: Flat Pattern")
        .submit_label("Place blank")
        .cancel_label("Cancel")
        .width(480.0)
        .validate_on_submit(true)
        .with_row(DialogRow::single(DialogControl::StyledText {
            text: about.into(),
            style: TextStyle::Muted,
            align_h: None,
        }))
        .with_row(DialogRow::single(DialogControl::RadioGroup {
            id: "reference".into(),
            label: "The profile's lines follow the".into(),
            options: Reference::ALL
                .iter()
                .map(|r| r.label().to_string())
                .collect(),
            default_index: Reference::ALL
                .iter()
                .position(|r| *r == s.reference)
                .unwrap_or(0),
            horizontal: false,
        }));
    for row in sheet_rows(s) {
        dialog = dialog.with_row(row);
    }
    dialog = dialog
        .with_row(heading("Blank"))
        .with_row(DialogRow::single(number(
            "width",
            "Width: length of the bend lines (mm)",
            s.width,
            Some(0.0),
            1.0,
        )))
        .with_row(DialogRow::new(vec![
            DialogControl::Checkbox {
                id: "notes".into(),
                label: "Bend notes".into(),
                default: s.notes,
            },
            DialogControl::Checkbox {
                id: "dims".into(),
                label: "Dimensions".into(),
                default: s.dims,
            },
        ]))
        .with_row(DialogRow::new(vec![DialogControl::Checkbox {
            id: "tangents".into(),
            label: "Bend zone lines".into(),
            default: s.tangents,
        }]))
        .with_row(heading("Result"));
    for (id, value) in FLAT_LABELS.iter().zip(flat_results(vertices, closed, s)) {
        dialog = dialog.with_row(label(id, value));
    }
    dialog.tooltips.insert(
        "reference".into(),
        "Outside: the polyline is drawn to the outside of each bend (outside dimensions). \
         Sharp corners use the inside radius above; arcs in the polyline keep their own radius."
            .into(),
    );
    dialog.tooltips.insert(
        "tangents".into(),
        "Lines where each bend zone starts and ends, on layer BEND_TANGENT.".into(),
    );
    with_sheet_extras(dialog, s)
}

#[derive(PartialEq)]
enum Stage {
    Dialog,
    Place,
}

/// SM_FLAT after the profile is known: the options with a live flat length,
/// then the blank follows the cursor until it is placed.
pub struct FlatCommand {
    vertices: Vec<Vertex>,
    closed: bool,
    about: String,
    settings: Settings,
    stage: Stage,
    flat: Option<FlatPattern>,
}

impl FlatCommand {
    pub fn new(vertices: Vec<Vertex>, closed: bool, about: String) -> Self {
        FlatCommand {
            vertices,
            closed,
            about,
            settings: settings::current(),
            stage: Stage::Dialog,
            flat: None,
        }
    }

    fn options(&self) -> draw::Options {
        draw::Options {
            width: self.settings.width,
            notes: self.settings.notes,
            dims: self.settings.dims,
            tangents: self.settings.tangents,
            sheet: format!(
                "{} ({} dims)",
                self.settings.describe(),
                self.settings.reference.key()
            ),
        }
    }
}

impl InteractiveCommand for FlatCommand {
    fn prompt(&self) -> String {
        match self.stage {
            Stage::Dialog => "Flat pattern options".into(),
            Stage::Place => "Pick the lower-left corner of the blank".into(),
        }
    }
    fn modal_dialog(&self) -> Option<DialogDef> {
        (self.stage == Stage::Dialog)
            .then(|| flat_dialog(&self.vertices, self.closed, &self.about, &self.settings))
    }
    fn on_dialog_action(&mut self, event: DialogEvent) -> DialogActionResponse {
        self.settings.read(&values_of(&event));
        let is_submit = event.action == "submit";
        match flat_of(&self.vertices, self.closed, &self.settings) {
            Ok(_) if is_submit => DialogActionResponse::Submit,
            _ => {
                let results = flat_results(&self.vertices, self.closed, &self.settings);
                let mut out = HashMap::new();
                enabled_updates(&self.settings, &mut out);
                for (id, value) in FLAT_LABELS.iter().zip(results) {
                    out.insert(id.to_string(), text(value));
                }
                DialogActionResponse::UpdateValues(out)
            }
        }
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CommandStep {
        match response {
            DialogResponse::Submitted(values) => {
                self.settings.read(&values);
                match flat_of(&self.vertices, self.closed, &self.settings) {
                    Ok(flat) => {
                        settings::remember(&self.settings);
                        self.flat = Some(flat);
                        self.stage = Stage::Place;
                        CommandStep::NeedPoint
                    }
                    Err(_) => CommandStep::Cancel,
                }
            }
            DialogResponse::Cancelled => CommandStep::Cancel,
        }
    }
    fn on_cursor_move(&mut self, pt: [f64; 3]) -> Vec<PreviewWire> {
        match (&self.stage, &self.flat) {
            (Stage::Place, Some(flat)) => draw::preview(flat, pt, self.settings.width),
            _ => Vec::new(),
        }
    }
    fn on_point(&mut self, pt: [f64; 3]) -> CommandStep {
        match (&self.stage, &self.flat) {
            (Stage::Place, Some(flat)) => {
                CommandStep::CommitManyAndEnd(draw::blank(flat, pt, &self.options()))
            }
            _ => CommandStep::NeedPoint,
        }
    }
    fn on_enter(&mut self) -> CommandStep {
        CommandStep::Cancel
    }
}

/// SM_FLAT with nothing selected: pick the profile, then run SM_FLAT again.
pub struct PickProfile;

impl InteractiveCommand for PickProfile {
    fn prompt(&self) -> String {
        "Select the part's side profile (a polyline or a line)".into()
    }
    fn needs_object_pick(&self) -> bool {
        true
    }
    fn on_object_pick(&mut self, handle: Handle, _pt: [f64; 3]) -> CommandStep {
        *PENDING_PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        CommandStep::Dispatch("SM_FLAT".into())
    }
    fn on_point(&mut self, _pt: [f64; 3]) -> CommandStep {
        CommandStep::NeedPoint
    }
}

// ── Unfold ──────────────────────────────────────────────────────────────────

/// The blank of the solid by the settings, or the reason there is none.
fn blank_of(solid: &Solid, s: &Settings, flip: bool) -> Result<Blank, String> {
    if let Some(what) = unfinished(s, false, false) {
        return Err(format!("enter the {what}"));
    }
    let mut blank = unfold(solid, &s.method()?, s.radius, flip)?;
    relieve(&mut blank, s.relief)?;
    Ok(blank)
}

const UNFOLD_LABELS: [&str; 4] = ["r_blank", "r_finished", "r_bends", "r_warn"];

fn unfold_results(blank: &Result<Blank, String>, s: &Settings) -> [String; 4] {
    match blank {
        Ok(b) => {
            let bends: Vec<String> = b
                .bends
                .iter()
                .map(|b| {
                    format!(
                        "{} {} {}° R{}",
                        b.number,
                        if b.up { "UP" } else { "DN" },
                        short(b.fold.angle_deg),
                        short(b.fold.radius)
                    )
                })
                .collect();
            [
                format!(
                    "Blank: {} × {} mm, {} mm sheet, {} cut-out{}{}",
                    short(b.size[0]),
                    short(b.size[1]),
                    short(b.thickness),
                    b.inner.len(),
                    if b.inner.len() == 1 { "" } else { "s" },
                    s.weight(b.area)
                        .map(|kg| format!(", {} kg", short(kg)))
                        .unwrap_or_default()
                ),
                if bends.is_empty() {
                    String::new()
                } else {
                    let [l, w, h] = b.finished.map(short);
                    format!("Finished part: {l} × {w} × {h} mm outside")
                },
                if bends.is_empty() {
                    "No bends: the part is flat.".to_string()
                } else {
                    format!("Bends: {}", bends.join(", "))
                },
                b.warnings
                    .iter()
                    .map(|w| check(w))
                    .chain(radius_warnings(
                        s,
                        b.thickness,
                        b.bends.iter().map(|b| b.fold.radius),
                    ))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ]
        }
        Err(e) => [
            "Blank: —".to_string(),
            String::new(),
            check(e),
            String::new(),
        ],
    }
}

/// SM_UNFOLD after the solid is read: the options with the blank's figures,
/// then the blank follows the cursor until it is placed.
pub struct UnfoldCommand {
    solid: Solid,
    thickness: f64,
    settings: Settings,
    flip: bool,
    stage: Stage,
    blank: Option<Blank>,
}

impl UnfoldCommand {
    pub fn new(solid: Solid, thickness: f64) -> Self {
        UnfoldCommand {
            solid,
            thickness,
            settings: Settings {
                thickness,
                ..settings::current()
            },
            flip: false,
            stage: Stage::Dialog,
            blank: None,
        }
    }

    fn read(&mut self, values: &HashMap<String, DialogValue>) {
        self.settings.read(values);
        // The part says how thick it is.
        self.settings.thickness = self.thickness;
        if let Some(DialogValue::Bool(flip)) = values.get("flip") {
            self.flip = *flip;
        }
    }

    fn work_out(&self) -> Result<Blank, String> {
        blank_of(&self.solid, &self.settings, self.flip)
    }

    fn dialog(&self) -> DialogDef {
        let mut dialog = DialogDef::new("Sheet Metal: Unfold")
            .submit_label("Place blank")
            .cancel_label("Cancel")
            .width(500.0)
            .validate_on_submit(true)
            .with_row(DialogRow::single(DialogControl::StyledText {
                text: "The thickness and the radii of round bends are read from the solid. The \
                       radius below is for bends modelled as sharp corners."
                    .into(),
                style: TextStyle::Muted,
                align_h: None,
            }));
        for row in sheet_rows(&self.settings) {
            dialog = dialog.with_row(row);
        }
        dialog = dialog
            .with_row(heading("Blank"))
            .with_row(DialogRow::new(vec![
                DialogControl::Checkbox {
                    id: "notes".into(),
                    label: "Bend notes".into(),
                    default: self.settings.notes,
                },
                DialogControl::Checkbox {
                    id: "dims".into(),
                    label: "Dimensions".into(),
                    default: self.settings.dims,
                },
            ]))
            .with_row(DialogRow::new(vec![
                DialogControl::Checkbox {
                    id: "tangents".into(),
                    label: "Bend zone lines".into(),
                    default: self.settings.tangents,
                },
                DialogControl::Checkbox {
                    id: "flip".into(),
                    label: "Show the other side".into(),
                    default: self.flip,
                },
            ]))
            .with_row(heading("Relief cuts"))
            .with_row(DialogRow::single(DialogControl::RadioGroup {
                id: "relief".into(),
                label: "Where a bend would tear the sheet".into(),
                options: Shape::LABELS.iter().map(|l| l.to_string()).collect(),
                default_index: self.settings.relief.shape as usize,
                horizontal: true,
            }))
            .with_row(DialogRow::new(vec![
                number(
                    "relief_width",
                    "Width (mm)",
                    self.settings.relief.width,
                    Some(0.0),
                    0.5,
                ),
                number(
                    "relief_depth",
                    "Depth (mm)",
                    self.settings.relief.depth,
                    Some(0.0),
                    0.5,
                ),
            ]))
            .with_row(heading("Result"));
        for (id, value) in UNFOLD_LABELS
            .iter()
            .zip(unfold_results(&self.work_out(), &self.settings))
        {
            dialog = dialog.with_row(label(id, value));
        }
        dialog.disabled.push("thickness".into());
        if self.settings.relief.shape == Shape::None {
            dialog.disabled.push("relief_width".into());
            dialog.disabled.push("relief_depth".into());
        }
        let tips = [
            (
                "relief",
                "Cut beside a bend that ends next to flat material, and in corners where two \
                 bends meet. Reliefs modelled in the part are kept as they are.",
            ),
            (
                "relief_width",
                "0 = automatic: the sheet thickness, at least 1 mm.",
            ),
            (
                "relief_depth",
                "How far the cut goes into the flat, from where the bend starts. 0 = automatic: \
                 inside radius plus thickness. Corner cuts take their size from the bends.",
            ),
        ];
        for (id, tip) in tips {
            dialog.tooltips.insert(id.into(), tip.into());
        }
        dialog.tooltips.insert(
            "flip".into(),
            "Turns the blank over: bends up become bends down. The size stays the same.".into(),
        );
        with_sheet_extras(dialog, &self.settings)
    }
}

impl InteractiveCommand for UnfoldCommand {
    fn prompt(&self) -> String {
        match self.stage {
            Stage::Dialog => "Unfold options".into(),
            Stage::Place => "Pick the lower-left corner of the blank".into(),
        }
    }
    fn modal_dialog(&self) -> Option<DialogDef> {
        (self.stage == Stage::Dialog).then(|| self.dialog())
    }
    fn on_dialog_action(&mut self, event: DialogEvent) -> DialogActionResponse {
        self.read(&values_of(&event));
        let blank = self.work_out();
        if blank.is_ok() && event.action == "submit" {
            return DialogActionResponse::Submit;
        }
        let mut out = HashMap::new();
        enabled_updates(&self.settings, &mut out);
        let cut = self.settings.relief.shape != Shape::None;
        for id in ["relief_width", "relief_depth"] {
            out.insert(id.into(), DialogValue::Enabled(cut));
        }
        for (id, value) in UNFOLD_LABELS
            .iter()
            .zip(unfold_results(&blank, &self.settings))
        {
            out.insert(id.to_string(), text(value));
        }
        DialogActionResponse::UpdateValues(out)
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CommandStep {
        let DialogResponse::Submitted(values) = response else {
            return CommandStep::Cancel;
        };
        self.read(&values);
        match self.work_out() {
            Ok(blank) => {
                settings::remember(&self.settings);
                self.blank = Some(blank);
                self.stage = Stage::Place;
                CommandStep::NeedPoint
            }
            Err(_) => CommandStep::Cancel,
        }
    }
    fn on_cursor_move(&mut self, pt: [f64; 3]) -> Vec<PreviewWire> {
        match (&self.stage, &self.blank) {
            (Stage::Place, Some(blank)) => draw::unfolded_preview(blank, pt),
            _ => Vec::new(),
        }
    }
    fn on_point(&mut self, pt: [f64; 3]) -> CommandStep {
        match (&self.stage, &self.blank) {
            (Stage::Place, Some(blank)) => {
                let method = self
                    .settings
                    .method()
                    .map(|m| m.describe())
                    .unwrap_or_default();
                let options = draw::Options {
                    width: 0.0,
                    notes: self.settings.notes,
                    dims: self.settings.dims,
                    tangents: self.settings.tangents,
                    sheet: format!(
                        "t {} mm, {}, {method}{}",
                        short(self.thickness),
                        self.settings.material().label,
                        self.settings
                            .weight(blank.area)
                            .map(|kg| format!(", {} kg", short(kg)))
                            .unwrap_or_default()
                    ),
                };
                CommandStep::CommitManyAndEnd(draw::unfolded(blank, pt, &options))
            }
            _ => CommandStep::NeedPoint,
        }
    }
    fn on_enter(&mut self) -> CommandStep {
        CommandStep::Cancel
    }
}

/// The dialog of SM_EXPORT: which file, and whether the bend lines go along.
pub fn export_dialog(about: String, path: String, bends: bool) -> DialogDef {
    DialogDef::new("Sheet Metal: Export DXF")
        .submit_label("Export")
        .width(480.0)
        .with_row(DialogRow::single(DialogControl::InfoText {
            text: about,
            align_h: None,
        }))
        .with_row(DialogRow::single(DialogControl::FilePicker {
            id: "path".into(),
            label: "DXF file".into(),
            default_path: path,
            filter_name: "Drawing exchange (DXF)".into(),
            extensions: vec!["dxf".into()],
            save: true,
        }))
        .with_row(DialogRow::single(DialogControl::Checkbox {
            id: "bends".into(),
            label: "Bend lines too (layers BEND_UP and BEND_DOWN)".into(),
            default: bends,
        }))
}

/// SM_UNFOLD with nothing selected: pick the solid, then run SM_UNFOLD again.
pub struct PickSolid;

impl InteractiveCommand for PickSolid {
    fn prompt(&self) -> String {
        "Select the bent part (a 3D solid)".into()
    }
    fn needs_object_pick(&self) -> bool {
        true
    }
    fn on_object_pick(&mut self, handle: Handle, _pt: [f64; 3]) -> CommandStep {
        *PENDING_SOLID.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        CommandStep::Dispatch("SM_UNFOLD".into())
    }
    fn on_point(&mut self, _pt: [f64; 3]) -> CommandStep {
        CommandStep::NeedPoint
    }
}

// ── Forms ───────────────────────────────────────────────────────────────────

/// What a form's work has to say, for the dispatch of SM_REPORT to print.
pub static REPORT: Mutex<Vec<Result<String, String>>> = Mutex::new(Vec::new());

/// The answers of a submitted form, and what to tell the user about them.
type Work = Box<dyn FnOnce(&HashMap<String, DialogValue>) -> Vec<Result<String, String>> + Send>;

/// A dialog that is filled in once. The host hands a dialog's answers only to
/// a running command, so a plain form is one too.
pub struct Form {
    dialog: DialogDef,
    work: Option<Work>,
}

impl Form {
    pub fn new(
        dialog: DialogDef,
        work: impl FnOnce(&HashMap<String, DialogValue>) -> Vec<Result<String, String>> + Send + 'static,
    ) -> Self {
        Form {
            dialog,
            work: Some(Box::new(work)),
        }
    }
}

impl InteractiveCommand for Form {
    fn prompt(&self) -> String {
        self.dialog.title.clone()
    }
    fn on_point(&mut self, _pt: [f64; 3]) -> CommandStep {
        CommandStep::NeedPoint
    }
    fn modal_dialog(&self) -> Option<DialogDef> {
        self.work.is_some().then(|| self.dialog.clone())
    }
    fn on_dialog_action(&mut self, event: DialogEvent) -> DialogActionResponse {
        // Only the sheet's fields depend on one another.
        let mut out = HashMap::new();
        if let Some(DialogValue::Choice { index, .. }) = values_of(&event).get("method") {
            for (id, on) in method_fields(*index) {
                out.insert(id.into(), DialogValue::Enabled(on));
            }
        }
        DialogActionResponse::UpdateValues(out)
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CommandStep {
        let work = self.work.take();
        let (DialogResponse::Submitted(values), Some(work)) = (response, work) else {
            return CommandStep::Cancel;
        };
        *REPORT.lock().unwrap_or_else(|e| e.into_inner()) = work(&values);
        CommandStep::Dispatch("SM_REPORT".into())
    }
}

// ── Settings ────────────────────────────────────────────────────────────────

pub fn settings_dialog(s: &Settings) -> DialogDef {
    let mut dialog = DialogDef::new("Sheet Metal: Settings")
        .submit_label("Save")
        .width(460.0);
    for row in sheet_rows(s) {
        dialog = dialog.with_row(row);
    }
    dialog = dialog
        .with_row(heading("Flat patterns"))
        .with_row(DialogRow::single(DialogControl::RadioGroup {
            id: "reference".into(),
            label: "Profiles are drawn to the".into(),
            options: Reference::ALL
                .iter()
                .map(|r| r.label().to_string())
                .collect(),
            default_index: Reference::ALL
                .iter()
                .position(|r| *r == s.reference)
                .unwrap_or(0),
            horizontal: false,
        }))
        .with_row(DialogRow::single(number(
            "width",
            "Blank width (mm)",
            s.width,
            Some(0.0),
            1.0,
        )))
        .with_row(DialogRow::new(vec![
            DialogControl::Checkbox {
                id: "notes".into(),
                label: "Bend notes".into(),
                default: s.notes,
            },
            DialogControl::Checkbox {
                id: "dims".into(),
                label: "Dimensions".into(),
                default: s.dims,
            },
        ]))
        .with_row(DialogRow::new(vec![DialogControl::Checkbox {
            id: "tangents".into(),
            label: "Bend zone lines".into(),
            default: s.tangents,
        }]));
    with_sheet_extras(dialog, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::profile_from_legs;
    use ocs_plugin_api::host::EntityType;

    fn event(id: &str, action: &str, value: DialogValue) -> DialogEvent {
        DialogEvent {
            control_id: id.into(),
            action: action.into(),
            value: Some(value),
            current_values: HashMap::new(),
        }
    }

    fn label_text(r: &DialogActionResponse, id: &str) -> String {
        match r {
            DialogActionResponse::UpdateValues(v) => match v.get(id) {
                Some(DialogValue::Text(t)) => t.clone(),
                other => panic!("{id}: {other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    fn command() -> FlatCommand {
        let p = profile_from_legs(&[50.0, 100.0, 50.0], &[90.0, 90.0]).unwrap();
        let mut c = FlatCommand::new(p, false, "test".into());
        c.settings = Settings {
            method: M_KFACTOR,
            k: 0.33,
            thickness: 2.0,
            radius: 2.0,
            width: 300.0,
            ..Settings::default()
        };
        c
    }

    #[test]
    fn the_flat_command_runs_from_dialog_to_blank() {
        let mut c = command();
        let dialog = c.modal_dialog().expect("the options open first");
        assert!(dialog.validate_on_submit);
        // Live: the flat length follows the thickness.
        let r = c.on_dialog_action(event("thickness", "change", DialogValue::Number(1.5)));
        let t = label_text(&r, "r_flat");
        assert!(
            t.starts_with("Flat blank: ") && t.contains("× 300 mm, ") && t.ends_with(" kg"),
            "{t}"
        );
        assert_eq!(
            label_text(&r, "r_finished"),
            "Finished part: 50 × 100 × 50 mm outside, 300 mm wide"
        );
        // A hard temper bent too tight is warned of.
        let hard = DialogValue::Choice {
            index: crate::material::find("al6063_t6").unwrap(),
            text: String::new(),
        };
        let r = c.on_dialog_action(event("material", "change", hard));
        assert!(label_text(&r, "r_detail").contains("may crack 1.5 mm Aluminium 6063-T6"));
        // An unfinished number is named, not a crash.
        let r = c.on_dialog_action(event("radius", "change", DialogValue::Text("".into())));
        assert!(label_text(&r, "r_detail").contains("inside radius"));
        c.on_dialog_action(event("radius", "change", DialogValue::Number(2.0)));
        c.on_dialog_action(event("thickness", "change", DialogValue::Number(2.0)));
        // OK validates, then the response moves on to placing.
        let ok = c.on_dialog_action(event("accept", "submit", DialogValue::Bool(true)));
        assert_eq!(ok, DialogActionResponse::Submit);
        let step = c.on_dialog_response(DialogResponse::Submitted(HashMap::new()));
        assert!(matches!(step, CommandStep::NeedPoint));
        assert!(c.modal_dialog().is_none());
        assert_eq!(c.on_cursor_move([10.0, 20.0, 0.0]).len(), 3);
        let CommandStep::CommitManyAndEnd(entities) = c.on_point([10.0, 20.0, 0.0]) else {
            panic!("the blank is committed");
        };
        let layers: Vec<&str> = entities
            .iter()
            .map(|e| match e {
                EntityType::LwPolyline(p) => p.common.layer.as_str(),
                EntityType::Line(l) => l.common.layer.as_str(),
                EntityType::Text(t) => t.common.layer.as_str(),
                EntityType::Dimension(d) => d.base().common.layer.as_str(),
                _ => "?",
            })
            .collect();
        assert_eq!(
            layers,
            [
                "CUT_OUTER",
                "BEND_UP",
                "BEND_UP",
                "BEND_NOTES",
                "BEND_NOTES",
                "BEND_NOTES",
                "BEND_NOTES",
                "BLANK_DIMS",
                "BLANK_DIMS",
                "BLANK_DIMS",
                "BLANK_DIMS",
                "BLANK_DIMS"
            ]
        );
        let EntityType::LwPolyline(outline) = &entities[0] else {
            unreachable!()
        };
        let far = outline.vertices[2].location;
        let length = 184.0 + 2.0 * std::f64::consts::FRAC_PI_2 * 2.66;
        assert!((far.x - (10.0 + length)).abs() < 1e-9 && (far.y - 320.0).abs() < 1e-9);
    }

    #[test]
    fn a_bad_profile_keeps_the_dialog_open_with_the_reason() {
        let p = profile_from_legs(&[3.0, 50.0], &[90.0]).unwrap();
        let mut c = FlatCommand::new(p, false, "test".into());
        c.settings.method = M_KFACTOR;
        let r = c.on_dialog_action(event("accept", "submit", DialogValue::Bool(true)));
        assert!(label_text(&r, "r_detail").contains("too short"));
    }

    #[test]
    fn the_calculator_answers_as_you_type() {
        let mut c = BendCalc {
            settings: Settings {
                method: M_KFACTOR,
                k: 0.33,
                ..Settings::default()
            },
            open: true,
        };
        assert!(c.modal_dialog().is_some());
        let r = c.on_dialog_action(event("angle", "change", DialogValue::Number(90.0)));
        assert_eq!(label_text(&r, "r_ba"), "Bend allowance (BA): 4.178 mm");
        assert_eq!(label_text(&r, "r_bd"), "Bend deduction (BD): 3.822 mm");
        // Included 135° is a 45° bend.
        let r = c.on_dialog_action(event(
            "angle_kind",
            "change",
            DialogValue::Choice {
                index: 1,
                text: String::new(),
            },
        ));
        let r = match r {
            DialogActionResponse::UpdateValues(_) => {
                c.on_dialog_action(event("angle", "change", DialogValue::Number(135.0)))
            }
            other => other,
        };
        assert!(label_text(&r, "r_note").starts_with("Bent 45°"));
        // Switching the method turns its field on.
        let r = c.on_dialog_action(event(
            "method",
            "change",
            DialogValue::Choice {
                index: M_TABLE,
                text: String::new(),
            },
        ));
        let DialogActionResponse::UpdateValues(v) = &r else {
            unreachable!()
        };
        assert_eq!(v.get("table"), Some(&DialogValue::Enabled(true)));
        assert_eq!(v.get("k"), Some(&DialogValue::Enabled(false)));
        assert!(label_text(&r, "r_note").contains("CSV"));
    }
}

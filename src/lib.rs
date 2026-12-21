// SPDX-License-Identifier: GPL-3.0-only
//! Sheet metal tools for Open CAD Studio.
//!
//! - `SM_UNFOLD`: the flat blank of a bent 3D solid, holes and cut-outs
//!   included.
//! - `SM_EXPORT`: the flat blanks of the drawing as DXF files for the laser.
//! - `SM_FLAT`: the flat blank of a press-brake part from its side profile,
//!   with bend lines (up/down) and notes on their own layers.
//! - `SM_BENDCALC`: bend allowance, deduction, setbacks and K-factor of one
//!   bend, updating as you type.
//! - `SM_TABLE`: writes the active bend table to a CSV file to edit with your
//!   own measured values.
//! - `SM_SETTINGS`: material, thickness, radius and how bends are worked out.
//!
//! The bend table maths and the shipped DIN 6935 tables are ported from
//! MitCad (MIT License); see `table.rs` and `LICENSES/MIT-MitCad.txt`.

pub mod bend;
pub mod draw;
pub mod dxf;
pub mod material;
pub mod profile;
pub mod relief;
pub mod settings;
pub mod solid;
pub mod table;
pub mod ui;
pub mod unfold;

use ocs_plugin_api::dialog::{DialogControl, DialogDef, DialogRow, DialogValue};
use ocs_plugin_api::host::acadrust::entities::EntityType as Entity;
use ocs_plugin_api::host::{BuiltinPlugin, Handle, HostApi, PluginTool};
use ocs_plugin_api::manifest::{ApiVersion, PluginManifest};
use ocs_plugin_api::ribbon::{CadModule, IconKind, ModuleEvent, RibbonGroup, RibbonItem, ToolDef};

use crate::bend::{fold, Method};
use crate::material::{Material, MATERIALS};
use crate::profile::{develop, profile_from_legs, Reference, Sheet, Vertex};
use crate::solid::Solid;
use crate::table::{short, write_csv};

// Keep in sync with `plugin.toml`.
static MANIFEST: PluginManifest = PluginManifest {
    id: "opencad.sheetmetal",
    name: "Sheet Metal",
    version: env!("CARGO_PKG_VERSION"),
    description: "Flat patterns, bend allowance and bend tables for press-brake parts.",
    api_version: ApiVersion::CURRENT,
    ribbon_order: 60,
    xdata_apps: &[],
    command_prefixes: &["SM_"],
};

struct SheetMetalTab;

fn tool(id: &'static str, label: &'static str, icon: &'static [u8]) -> ToolDef {
    ToolDef {
        id,
        label,
        icon: IconKind::Svg(icon),
        event: ModuleEvent::Command(id.to_string()),
    }
}

impl CadModule for SheetMetalTab {
    fn id(&self) -> &'static str {
        "sheetmetal"
    }
    fn title(&self) -> &'static str {
        "Sheet Metal"
    }
    fn ribbon_groups(&self) -> &[RibbonGroup] {
        static GROUPS: std::sync::OnceLock<Vec<RibbonGroup>> = std::sync::OnceLock::new();
        GROUPS.get_or_init(|| {
            vec![
                RibbonGroup {
                    title: "Flat Pattern",
                    tools: vec![
                        RibbonItem::LargeTool(tool(
                            "SM_UNFOLD",
                            "Unfold",
                            include_bytes!("../assets/unfold.svg"),
                        )),
                        RibbonItem::LargeTool(tool(
                            "SM_FLAT",
                            "Flat Blank",
                            include_bytes!("../assets/flat.svg"),
                        )),
                        RibbonItem::LargeTool(tool(
                            "SM_EXPORT",
                            "Export DXF",
                            include_bytes!("../assets/export.svg"),
                        )),
                    ],
                },
                RibbonGroup {
                    title: "Bends",
                    tools: vec![
                        RibbonItem::LargeTool(tool(
                            "SM_BENDCALC",
                            "Bend Calculator",
                            include_bytes!("../assets/calc.svg"),
                        )),
                        RibbonItem::LabeledTool(tool(
                            "SM_TABLE",
                            "Bend Table",
                            include_bytes!("../assets/table.svg"),
                        )),
                    ],
                },
                RibbonGroup {
                    title: "Setup",
                    tools: vec![RibbonItem::LargeTool(tool(
                        "SM_SETTINGS",
                        "Sheet Settings",
                        include_bytes!("../assets/settings.svg"),
                    ))],
                },
            ]
        })
    }
}

/// A picked entity as a profile: its vertices, whether it is closed and a
/// line describing it. Polylines drawn upside down (normal along -Z) are
/// mirrored so left and right turns read as seen from above.
fn profile_of(entity: &Entity) -> Result<(Vec<Vertex>, bool, String), String> {
    match entity {
        Entity::LwPolyline(p) => {
            let flip = p.normal.z < 0.0;
            let vertices = p
                .vertices
                .iter()
                .map(|v| Vertex {
                    x: if flip { -v.location.x } else { v.location.x },
                    y: v.location.y,
                    bulge: if flip { -v.bulge } else { v.bulge },
                })
                .collect();
            Ok((vertices, p.is_closed, "polyline".into()))
        }
        Entity::Polyline2D(p) => {
            let flip = p.normal.z < 0.0;
            let vertices = p
                .vertices
                .iter()
                .map(|v| Vertex {
                    x: if flip { -v.location.x } else { v.location.x },
                    y: v.location.y,
                    bulge: if flip { -v.bulge } else { v.bulge },
                })
                .collect();
            Ok((vertices, p.flags.is_closed(), "polyline".into()))
        }
        Entity::Line(l) => Ok((
            vec![
                Vertex::line(l.start.x, l.start.y),
                Vertex::line(l.end.x, l.end.y),
            ],
            false,
            "line".into(),
        )),
        _ => Err(
            "pick the part's side profile drawn as one polyline. Lines and arcs drawn \
                  separately can be joined into one with JOIN (or PEDIT, Join)"
                .into(),
        ),
    }
}

fn read_entity(host: &dyn HostApi, handle: Handle) -> Option<Entity> {
    host.entities_batch(&[handle])
        .ok()
        .and_then(|mut v| v.pop().flatten())
}

fn flat_command(host: &mut dyn HostApi) {
    let pending = ui::PENDING_PROFILE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let handle = match pending {
        Some(h) => h,
        None => {
            let selection = host.selection();
            match selection.len() {
                0 => {
                    host.start_interactive(Box::new(ui::PickProfile));
                    return;
                }
                1 => selection[0],
                n => {
                    host.push_error(&format!(
                        "Sheet Metal: {n} objects are selected; select only the part's side \
                         profile, or nothing and pick it"
                    ));
                    return;
                }
            }
        }
    };
    let Some(entity) = read_entity(host, handle) else {
        host.push_error("Sheet Metal: the picked object could not be read; pick it again");
        return;
    };
    let (vertices, closed, kind) = match profile_of(&entity) {
        Ok(p) => p,
        Err(e) => {
            host.push_error(&format!("Sheet Metal: {e}"));
            return;
        }
    };
    for layer in draw::layers() {
        let _ = host.add_layer(layer);
    }
    let segments = vertices.len().saturating_sub(1);
    let about = format!(
        "Profile: a {kind} of {segments} segment{}. Sharp corners take the inside radius below; \
         arcs keep their own.",
        if segments == 1 { "" } else { "s" }
    );
    host.start_interactive(Box::new(ui::FlatCommand::new(vertices, closed, about)));
}

fn unfold_command(host: &mut dyn HostApi) {
    let pending = ui::PENDING_SOLID
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let handle = match (pending, host.selection().as_slice()) {
        (Some(h), _) => h,
        (None, []) => {
            host.start_interactive(Box::new(ui::PickSolid));
            return;
        }
        (None, [one]) => *one,
        (None, many) => {
            host.push_error(&format!(
                "Sheet Metal: {} objects are selected; select one bent part, or nothing and \
                 pick it",
                many.len()
            ));
            return;
        }
    };
    let read = Solid::read(host, handle).and_then(|s| Ok((unfold::thickness(&s)?, s)));
    match read {
        Ok((thickness, solid)) => {
            for layer in draw::layers() {
                let _ = host.add_layer(layer);
            }
            host.start_interactive(Box::new(ui::UnfoldCommand::new(solid, thickness)));
        }
        Err(e) => host.push_error(&format!("Sheet Metal: {e}")),
    }
}

/// SM_EXPORT: the selected blanks, or all of the drawing's, as DXF files.
fn export_command(host: &mut dyn HostApi) {
    let mut handles = Vec::new();
    host.document_reader().for_each_entity(&mut |e| {
        if dxf::is_blank_layer(e.layer_name) {
            handles.push(e.handle);
        }
    });
    let read = host.entities_batch(&handles).map(|entities| {
        let found = handles.iter().copied().zip(entities);
        found.filter_map(|(h, e)| Some((h, e?))).collect::<Vec<_>>()
    });
    let mut blanks = match read.and_then(|entities| dxf::blanks(&entities)) {
        Ok(blanks) => blanks,
        Err(e) => return host.push_error(&format!("Sheet Metal: not exported: {e}")),
    };
    if blanks.is_empty() {
        return host.push_error(
            "Sheet Metal: there is no flat blank in the drawing (an outline on layer CUT_OUTER). \
             Make one with SM_UNFOLD or SM_FLAT",
        );
    }
    let selection = host.selection();
    let any = blanks.iter().any(|b| selection.contains(&b.outline));
    if any {
        blanks.retain(|b| selection.contains(&b.outline));
    }
    let about = if let [one] = &blanks[..] {
        format!(
            "Exports the flat blank of {} × {} mm: its outline, {} cut-out{} and {} bend line{}, \
             starting at 0,0, in millimetres. Dimensions and notes stay out.",
            short(one.size[0]),
            short(one.size[1]),
            one.cut.len() - 1,
            if one.cut.len() == 2 { "" } else { "s" },
            one.bends.len(),
            if one.bends.len() == 1 { "" } else { "s" },
        )
    } else {
        format!(
            "Exports {} flat blanks, each into a file of its own: -1, -2, … is added to the name. \
             {} Dimensions and notes stay out.",
            blanks.len(),
            if any {
                "These are the ones selected."
            } else {
                "To export only some, select their outlines first."
            }
        )
    };
    let name = if blanks.len() == 1 {
        blanks[0].name()
    } else {
        "blank".to_string()
    };
    let folder = host
        .document_path(host.tab_id())
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let path = folder.join(format!("{name}.dxf"));
    let dialog = ui::export_dialog(about, path.to_string_lossy().into_owned(), true);
    host.start_interactive(Box::new(ui::Form::new(dialog, move |v| {
        let Some(chosen) = chosen_path(v) else {
            return vec![Err("no file was chosen".into())];
        };
        let bends = !matches!(v.get("bends"), Some(DialogValue::Bool(false)));
        blanks
            .iter()
            .zip(dxf::paths(&chosen, blanks.len()))
            .map(|(blank, path)| {
                blank
                    .write(&path, bends)
                    .map(|()| {
                        format!(
                            "{} × {} mm blank saved to {}",
                            short(blank.size[0]),
                            short(blank.size[1]),
                            path.display()
                        )
                    })
                    .map_err(|e| format!("not saved: {e}"))
            })
            .collect()
    })));
}

/// Prints what the last form did.
fn report(host: &mut dyn HostApi) {
    let lines = std::mem::take(&mut *ui::REPORT.lock().unwrap_or_else(|e| e.into_inner()));
    for line in lines {
        match line {
            Ok(text) => host.push_info(&format!("Sheet Metal: {text}")),
            Err(text) => host.push_error(&format!("Sheet Metal: {text}")),
        }
    }
}

/// Keeps the sheet settings of a submitted dialog.
fn keep_settings(mut s: settings::Settings) -> Result<String, String> {
    let checked = s
        .sheet()
        .and_then(|sheet| fold(&sheet.method, sheet.thickness, sheet.radius, 90.0));
    let f = checked.map_err(|e| format!("not saved: {e}"))?;
    // A value the chosen method does not use must not stop the saving.
    let was = settings::current();
    for (new, old) in [(&mut s.k, was.k), (&mut s.measured, was.measured)] {
        if !new.is_finite() {
            *new = old;
        }
    }
    settings::remember(&s);
    Ok(format!(
        "{}. A 90° bend: BA {} mm, BD {} mm, K {}.",
        s.describe(),
        short(f.allowance),
        f.deduction.map(short).unwrap_or_default(),
        short(f.k_factor)
    ))
}

fn settings_command(host: &mut dyn HostApi) {
    let mut s = settings::current();
    let dialog = ui::settings_dialog(&s);
    host.start_interactive(Box::new(ui::Form::new(dialog, move |values| {
        s.read(values);
        vec![keep_settings(s)]
    })));
}

fn table_command(host: &mut dyn HostApi) {
    let s = settings::current();
    let method = match s.method() {
        Ok(m) => m,
        Err(e) => {
            host.push_error(&format!("Sheet Metal: {e}"));
            return;
        }
    };
    let Method::Table { name, values, rows } = method else {
        host.push_error(
            "Sheet Metal: the sheet settings use a single K-factor or measured value, not a \
             table. Choose the DIN 6935 table in SM_SETTINGS to write it out and edit it.",
        );
        return;
    };
    let name = format!("{} {name}", s.material().label);
    let file = name
        .to_lowercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let file = format!("{file}.csv");
    let dialog = DialogDef::new("Sheet Metal: Save Bend Table")
        .submit_label("Save")
        .with_row(DialogRow::single(DialogControl::InfoText {
            text: format!(
                "Saves the {name} table ({} rows) as CSV. Replace its values with ones measured \
                 on your press brake, then choose the file under \"My bend table\" in \
                 SM_SETTINGS.",
                rows.len()
            ),
            align_h: None,
        }))
        .with_row(DialogRow::single(DialogControl::FilePicker {
            id: "path".into(),
            label: "File".into(),
            default_path: file,
            filter_name: "Bend table (CSV)".into(),
            extensions: vec!["csv".into()],
            save: true,
        }));
    host.start_interactive(Box::new(ui::Form::new(dialog, move |v| {
        let Some(path) = chosen_path(v) else {
            return vec![Err("no file was chosen".into())];
        };
        let mut text = format!(
            "# {name} bend table written by the Open CAD Studio Sheet Metal plugin.\r\n\
             # Values are millimetres and degrees bent (90 = right angle).\r\n"
        );
        text.push_str(&write_csv(values, &rows));
        vec![match std::fs::write(&path, text) {
            Ok(()) => Ok(format!("bend table saved to {path}")),
            Err(e) => Err(format!("could not save {path}: {e}")),
        }]
    })));
}

/// The file a form's file picker names.
fn chosen_path(values: &std::collections::HashMap<String, DialogValue>) -> Option<String> {
    match values.get("path") {
        Some(DialogValue::FilePath(p) | DialogValue::Text(p)) if !p.trim().is_empty() => {
            Some(p.clone())
        }
        _ => None,
    }
}

// ── AI tools ────────────────────────────────────────────────────────────────

/// The `material` argument, mild steel without one. Before materials and
/// methods were told apart, `method` named the material.
fn material_arg(args: &serde_json::Value) -> Result<&'static Material, String> {
    let named = args["material"].as_str();
    let id = named.or_else(|| {
        args["method"]
            .as_str()
            .filter(|id| material::find(id).is_some())
    });
    let id = id.unwrap_or("steel");
    material::find(id)
        .map(|i| &MATERIALS[i])
        .ok_or_else(|| format!("unknown material '{id}': use one of {}", material_ids(", ")))
}

fn material_ids(between: &str) -> String {
    let ids: Vec<&str> = MATERIALS.iter().map(|m| m.id).collect();
    ids.join(between)
}

fn method_arg(args: &serde_json::Value) -> Result<Method, String> {
    match args["method"].as_str().unwrap_or("din6935") {
        "din6935" => Ok(Method::din6935()),
        "k_factor" => Ok(Method::KFactor(
            args["k_factor"]
                .as_f64()
                .ok_or("method k_factor needs k_factor")?,
        )),
        id if material::find(id).is_some() => Ok(Method::din6935()),
        id => Err(format!("unknown method '{id}': use din6935 or k_factor")),
    }
}

/// The schema of the arguments every AI tool takes for the sheet.
fn sheet_schema() -> String {
    format!(
        r#""material":{{"type":"string","enum":["{}"],"description":"For the radius warning. Default steel (mild)."}},"method":{{"type":"string","enum":["din6935","k_factor"],"description":"DIN 6935 table (starting values, the default) or a K-factor."}},"k_factor":{{"type":"number","description":"Neutral surface position, 0 to 1, for method k_factor."}}"#,
        material_ids("\",\"")
    )
}

fn fold_json(f: &bend::Fold) -> serde_json::Value {
    serde_json::json!({
        "bend_angle_deg": f.angle_deg,
        "bend_allowance_mm": f.allowance,
        "bend_deduction_mm": f.deduction,
        "outside_setback_mm": f.outside_setback,
        "inside_setback_mm": f.inside_setback,
        "k_factor": f.k_factor,
    })
}

struct SheetMetalPlugin;

impl BuiltinPlugin for SheetMetalPlugin {
    fn manifest(&self) -> &'static PluginManifest {
        &MANIFEST
    }
    fn ribbon(&self) -> Box<dyn CadModule> {
        Box::new(SheetMetalTab)
    }
    fn on_load(&mut self, host: &mut dyn HostApi) {
        for name in [
            "SM_UNFOLD",
            "SM_FLAT",
            "SM_EXPORT",
            "SM_BENDCALC",
            "SM_TABLE",
            "SM_SETTINGS",
        ] {
            host.register_command_name(name);
        }
    }
    fn dispatch(&self, host: &mut dyn HostApi, cmd: &str) -> bool {
        match cmd.trim().to_ascii_uppercase().as_str() {
            "SM_UNFOLD" => unfold_command(host),
            "SM_FLAT" => flat_command(host),
            "SM_EXPORT" => export_command(host),
            "SM_BENDCALC" => host.start_interactive(Box::new(ui::BendCalc::new())),
            "SM_TABLE" => table_command(host),
            "SM_SETTINGS" => settings_command(host),
            "SM_REPORT" => report(host),
            _ => return false,
        }
        true
    }

    fn tools(&self) -> Vec<PluginTool> {
        vec![
            PluginTool {
                name: "bend_calc".into(),
                description: "Bend allowance, bend deduction, setbacks and K-factor of one \
                              sheet metal bend (mm, degrees bent: 90 is a right angle)."
                    .into(),
                input_schema: format!(
                    r#"{{"type":"object","properties":{{"thickness":{{"type":"number"}},"radius":{{"type":"number","description":"Inside bend radius"}},"angle":{{"type":"number","description":"Degrees bent"}},{}}},"required":["thickness","radius","angle"],"additionalProperties":false}}"#,
                    sheet_schema()
                ),
            },
            PluginTool {
                name: "flat_length".into(),
                description: "Flat blank length of a press-brake part from its leg lengths \
                              and the signed bend angle between each pair of legs (positive \
                              bends up). Legs are measured to the outside, inside or centre \
                              of the sheet as `reference` says; sharp corners use `radius`."
                    .into(),
                input_schema: format!(
                    r#"{{"type":"object","properties":{{"legs":{{"type":"array","items":{{"type":"number"}}}},"angles":{{"type":"array","items":{{"type":"number"}}}},"thickness":{{"type":"number"}},"radius":{{"type":"number"}},"reference":{{"type":"string","enum":["outside","inside","centre"]}},{}}},"required":["legs","angles","thickness","radius"],"additionalProperties":false}}"#,
                    sheet_schema()
                ),
            },
        ]
    }

    fn call_tool(
        &mut self,
        _host: &mut dyn HostApi,
        name: &str,
        arguments: &str,
    ) -> Result<String, String> {
        run_tool(name, arguments)
    }
}

/// The AI tools' work, without the host they do not need.
fn run_tool(name: &str, arguments: &str) -> Result<String, String> {
    let args: serde_json::Value = serde_json::from_str(arguments).map_err(|e| e.to_string())?;
    let num = |key: &str| args[key].as_f64().ok_or(format!("'{key}' is required"));
    match name {
        "bend_calc" => {
            let f = fold(
                &method_arg(&args)?,
                num("thickness")?,
                num("radius")?,
                num("angle")?,
            )?;
            let mut out = fold_json(&f);
            out["radius_warning"] = material_arg(&args)?.warning(f.thickness, f.radius).into();
            Ok(out.to_string())
        }
        "flat_length" => {
            let list = |key: &str| -> Result<Vec<f64>, String> {
                args[key]
                    .as_array()
                    .ok_or(format!("'{key}' must be a list of numbers"))?
                    .iter()
                    .map(|v| v.as_f64().ok_or(format!("'{key}' must hold numbers")))
                    .collect()
            };
            let vertices = profile_from_legs(&list("legs")?, &list("angles")?)?;
            let reference = Reference::from_key(args["reference"].as_str().unwrap_or("outside"))
                .ok_or("reference is outside, inside or centre")?;
            let sheet = Sheet {
                thickness: num("thickness")?,
                radius: num("radius")?,
                method: method_arg(&args)?,
                reference,
            };
            let flat = develop(&vertices, false, &sheet)?;
            let grade = material_arg(&args)?;
            Ok(serde_json::json!({
                "flat_length_mm": flat.length,
                "flanges_mm": flat.flanges,
                "finished_outside_mm": flat.finished,
                "radius_warning": flat
                    .bends
                    .iter()
                    .find_map(|b| grade.warning(b.fold.thickness, b.fold.radius)),
                "bends": flat.bends.iter().map(|b| serde_json::json!({
                    "number": b.number,
                    "direction": if b.up { "up" } else { "down" },
                    "centre_from_start_mm": b.centre,
                    "fold": fold_json(&b.fold),
                })).collect::<Vec<_>>(),
            })
            .to_string())
        }
        _ => Err(format!("unknown tool '{name}'")),
    }
}

// The macro's C entry points take the host's raw pointers by its contract.
#[allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "the export_plugin! entry points are the host's C ABI"
)]
mod export {
    ocs_plugin_api::export_plugin!(super::SheetMetalPlugin);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocs_plugin_api::host::acadrust::entities::LwPolyline;
    use ocs_plugin_api::host::acadrust::Vector2;

    #[test]
    fn a_filleted_polyline_reads_as_a_profile() {
        let mut p = LwPolyline::new();
        p.add_point(Vector2::new(0.0, 0.0));
        p.add_point_with_bulge(Vector2::new(46.0, 0.0), (std::f64::consts::PI / 8.0).tan());
        p.add_point(Vector2::new(50.0, 4.0));
        p.add_point(Vector2::new(50.0, 50.0));
        let (v, closed, kind) = profile_of(&Entity::LwPolyline(p)).unwrap();
        assert!(!closed && kind == "polyline" && v.len() == 4);
        let sheet = Sheet {
            thickness: 2.0,
            radius: 2.0,
            method: Method::KFactor(0.33),
            reference: Reference::Outside,
        };
        let flat = develop(&v, false, &sheet).unwrap();
        assert_eq!(flat.bends.len(), 1);
        assert!(flat.bends[0].up);
    }

    #[test]
    fn the_ai_tools_answer() {
        for t in SheetMetalPlugin.tools() {
            serde_json::from_str::<serde_json::Value>(&t.input_schema).expect("schema is JSON");
        }
        let args = r#"{"legs":[50,100,50],"angles":[90,90],"thickness":2,"radius":2,"method":"k_factor","k_factor":0.33}"#;
        let v: serde_json::Value =
            serde_json::from_str(&run_tool("flat_length", args).unwrap()).unwrap();
        let l = v["flat_length_mm"].as_f64().unwrap();
        assert!(
            (l - (184.0 + std::f64::consts::PI * 2.66)).abs() < 1e-9,
            "{l}"
        );
        assert_eq!(v["bends"][1]["direction"], "up");
        let v: serde_json::Value = serde_json::from_str(
            &run_tool("bend_calc", r#"{"thickness":2,"radius":2,"angle":90}"#).unwrap(),
        )
        .unwrap();
        assert!((v["k_factor"].as_f64().unwrap() - 0.325).abs() < 1e-3);
        let hard = r#"{"thickness":3,"radius":3,"angle":90,"material":"al6063_t6"}"#;
        assert!(run_tool("bend_calc", hard).unwrap().contains("may crack"));
        // The way 0.1.0 named a material.
        run_tool(
            "bend_calc",
            r#"{"thickness":2,"radius":2,"angle":90,"method":"aluminium"}"#,
        )
        .unwrap();
        assert!(run_tool("bend_calc", r#"{"thickness":2}"#)
            .unwrap_err()
            .contains("radius"));
    }
}

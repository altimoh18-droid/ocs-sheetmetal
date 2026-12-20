# Sheet Metal for Open CAD Studio

Press-brake tools for [Open CAD Studio](https://github.com/HakanSeven12/OpenCADStudio):
draw the side profile of a part, get its flat blank with the bend lines on
their own layers, ready for the laser.

| Command | Ribbon | What it does |
|---|---|---|
| `SM_FLAT` | Sheet Metal › Flat Blank | Flat blank of a part from its side profile |
| `SM_BENDCALC` | Sheet Metal › Bend Calculator | BA, BD, setbacks and K-factor of one bend, live |
| `SM_TABLE` | Sheet Metal › Bend Table | Saves the active bend table as CSV to edit |
| `SM_SETTINGS` | Sheet Metal › Sheet Settings | Material, thickness, radius, bend method |

## Flat blank in four steps

1. Draw the part's side profile as **one polyline**, the way the part drawing
   dimensions it, for example `50 × 100 × 50` to the outside of a channel.
   Draw corners sharp (the inside radius from the settings is used) or as
   arcs with `FILLET` (each arc keeps its own radius).
2. Run `SM_FLAT` and pick the polyline (or select it first).
3. Say whether the lines follow the **outside**, **inside** or **middle** of
   the sheet, check the material, thickness, radius and blank width. The flat
   length updates as you type.
4. Click **Place blank** and pick where its lower-left corner goes.

The blank is drawn on these layers, the names laser and punch software
expects:

| Layer | Holds |
|---|---|
| `CUT_OUTER` | The blank's outline (closed polyline) |
| `BEND_UP` | Bend lines where the flange bends up (green) |
| `BEND_DOWN` | Bend lines where the flange bends down (red) |
| `BEND_TANGENT` | Start and end of each bend zone (optional) |
| `BEND_NOTES` | `1 UP 90° R2` at each bend and a title line (optional) |

**Up and down:** walking the polyline from its first point, a bend where it
turns left (counter-clockwise) is UP, a bend where it turns right is DOWN.

## How bends are worked out

Choose one in the settings:

- **Steel, stainless steel or aluminium (DIN 6935 table):** starting values
  for air bending from the DIN 6935 correction factor, for 0.5 to 6 mm sheet
  and 0.5 to 8 mm radii, linear between rows.
- **K-factor:** your own K (0.33 to 0.45 is usual for air bending).
- **Measured bend allowance or deduction (90°):** from a test piece bent on
  your press brake; other angles follow from the same neutral surface.
- **My bend table (CSV):** your own measured table. Run `SM_TABLE` to save the
  material table as a starting file, replace its values with measured ones,
  and choose that file here.

The CSV columns are `thickness`, `radius`, `angle` and either `allowance` or
`deduction` (any order; commas, semicolons or tabs; `#` comments allowed):

```csv
thickness_mm,radius_mm,angle_deg,allowance_mm
2,2,90,4.163
2,2,180,8.325
```

> The DIN 6935 tables are starting values. For blanks that bend to size first
> time, bend a test piece on your own tooling and use a measured value or your
> own table.

## Formulas

For a bend of `θ` degrees bent (90 = right angle; included angle = 180 − θ),
inside radius `r`, thickness `t`, K-factor `K`:

- Bend allowance `BA = θ·π/180 · (r + K·t)`
- Outside setback `OSSB = (r + t)·tan(θ/2)`, inside setback `ISB = r·tan(θ/2)`
- Bend deduction `BD = 2·OSSB − BA`
- Flat length = flat lengths of the flanges (each leg less the setbacks of its
  sharp corners) + the bend allowance of every bend.

## Install

From Open CAD Studio's **Plugin Manager**, add `altimoh18-droid/ocs-sheetmetal`.
Needs an Open CAD Studio build with plugin API 79 or newer.

To build it yourself:

```sh
cargo build --release
```

and copy the library from `target/release/` with `plugin.toml` into
`<config>/OpenCADStudio/plugins/opencad.sheetmetal/`, where `<config>` is
`%APPDATA%` on Windows, `~/Library/Application Support` on macOS and
`~/.config` on Linux. Your settings are kept in the same folder.

## Credits and licence

GPL-3.0-only. The bend table maths, its CSV format and the DIN 6935 tables in
`src/table.rs` are ported from [MitCad](https://github.com/mitcad/Mitcad),
Copyright (c) 2026 MitCad contributors, under the MIT License
([`LICENSES/MIT-MitCad.txt`](LICENSES/MIT-MitCad.txt)). The flat pattern
layer names follow MitCad's flat pattern DXF.

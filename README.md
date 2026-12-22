# Sheet Metal for Open CAD Studio

Press-brake tools for [Open CAD Studio](https://github.com/HakanSeven12/OpenCADStudio):
unfold a bent 3D part, or draw its side profile, and get its flat blank with the
holes and bend lines on their own layers, ready for the laser.

| Command | Ribbon | What it does |
|---|---|---|
| `SM_UNFOLD` | Sheet Metal › Unfold | Flat blank of a bent 3D solid, holes and cut-outs included |
| `SM_FLAT` | Sheet Metal › Flat Blank | Flat blank of a part from its side profile |
| `SM_EXPORT` | Sheet Metal › Export DXF | Only the flat blanks, as DXF files for the laser |
| `SM_BENDCALC` | Sheet Metal › Bend Calculator | BA, BD, setbacks and K-factor of one bend, live |
| `SM_TABLE` | Sheet Metal › Bend Table | Saves the active bend table as CSV to edit |
| `SM_SETTINGS` | Sheet Metal › Sheet Settings | Material, thickness, radius, bend method |

## Unfold a 3D part

1. Run `SM_UNFOLD` and pick the part (or select it first). It must be one 3D
   solid of one sheet thickness.
2. The dialog shows the blank's size, its bends and anything to check. The
   thickness and the radii of round bends are read from the solid. Bends
   modelled as sharp corners are bent with the inside radius you give.
3. Click **Place blank** and pick where its lower-left corner goes.

The blank is seen from the side most bends go up on; **Show the other side**
turns it over. Bends are worked out as set in Sheet Settings, the same way as
for `SM_FLAT`, so both commands give the same size.

**Relief cuts:** a sheet tears where a bend ends beside flat material and in
corners where two bends meet. Choose **Square** or **Round** and the cuts are
taken out of the outline: a slot on either side of a narrower flange, and a
cut-out where the bend lines of a corner cross. A width or depth of 0 is worked
out (the sheet thickness; inside radius plus thickness). With **None** the
dialog says where the sheet can tear. Reliefs modelled in the part are kept.

A part that closes on itself (a tray with closed corners, a tube) is opened
along its corners or one edge, and the dialog says so: check where the seam is
and leave the gap your corners need. Parts of more than one thickness, welded
from several sheets, or with bends that are not plain cylinders are refused
with the reason. Dimples, louvres and other formed features are not unfolded.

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
| `CUT_INNER` | Holes and cut-outs (closed polylines and circles) |
| `BEND_UP` | Bend lines where the flange bends up (green) |
| `BEND_DOWN` | Bend lines where the flange bends down (red) |
| `BEND_TANGENT` | Start and end of each bend zone (optional) |
| `BEND_NOTES` | `1 UP 90° R2` at each bend and a title line (optional) |
| `BLANK_DIMS` | The blank's size and where the bend lines lie (optional, never in the laser DXF) |

**Up and down (`SM_FLAT`):** walking the polyline from its first point, a bend where it
turns left (counter-clockwise) is UP, a bend where it turns right is DOWN.

## DXF files for the laser

`SM_EXPORT` writes the flat blanks of the drawing, or only those whose outline
is selected, each into a DXF file of its own: the outline, the holes and (if
wanted) the bend lines, with the lower-left corner at 0,0, in millimetres.
Dimensions, notes and 3D parts stay out. The files are DXF 2000.

## Materials

The material is chosen apart from the bend method. It gives the blank's weight
and a warning when a bend is tighter than published for that grade:

- **Steel:** mild, DC01, DC04, S235JR, S275JR, S355JR, A36, S355MC, S420MC,
  S500MC, S700MC, DX51D (GI), SECC (EG), Corten, Hardox 400 and 450
- **Stainless steel:** 201, 304, 304L, 310S, 316, 316L, 321, 409, 430, 2205
- **Aluminium:** 1050-H14, 1100-O and H14, 2024-T3, 3003-O and H14, 3105-H14,
  5005-H34, 5052-O, H32 and H34, 5083-H111, 5086-H32, 5754-H111 and H22,
  6061-O, T4 and T6, 6063-T5 and T6, 6082-T6, 7075-T6
- **Brass** and **copper**

The smallest radii come from the Aluminum Association's table, EN 10025-2
(along the grain) and mill or supplier data; the warning names which. Grades
without a published value here (stainless steel, for example) are only warned
of below half the thickness. For 6063-T6 the published guides differ, so the
warning starts at 3 × the thickness. Hard tempers need a test bend first.

## Finished sizes

`SM_FLAT` and `SM_UNFOLD` show the bent part's sizes, to its outside, beside
the blank's, and write them under the blank with the bend notes.

## How bends are worked out

Choose one in the settings:

- **DIN 6935 table:** starting values for air bending from the DIN 6935
  correction factor, for 0.4 to 12 mm sheet and 0.4 to 25 mm radii, linear
  between rows. The factor knows the radius and the thickness, not the
  material; measured values tell materials apart.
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

### Checked on a press brake

| Part (outside) | Sheet | Method | Blank | Bend lines from the edge |
|---|---|---|---|---|
| Channel 15 × 50 × 15, 70 long | 2 mm mild steel, R2 | DIN 6935 table | 72.326 × 70 mm | 13.08 and 59.24 mm |

Other materials, thicknesses and tooling still need a test piece of their own.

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
Needs Open CAD Studio 2026.52 (plugin API 81) or newer; `SM_UNFOLD` needs the
version after 2026.52 (plugin API 82).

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

The relief cuts use the
[cavalier_contours](https://github.com/jbuckmccready/cavalier_contours) library,
Copyright (c) 2021 Jedidiah Buck McCready, under the MIT License
([`LICENSES/MIT-cavalier_contours.txt`](LICENSES/MIT-cavalier_contours.txt)).

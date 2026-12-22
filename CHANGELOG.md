# Changelog

## 0.2.0

- `SM_UNFOLD`: flat blank of a bent 3D solid. Reads the thickness, the bends
  and their radii from the solid, carries holes and cut-outs along (layer
  `CUT_INNER`), stops bend lines at holes and notches, and gives the same size
  as `SM_FLAT` for the same part. Sharp corners take the shop's inside radius.
  Parts that cannot be laid flat are refused with the reason.
- Relief cuts in `SM_UNFOLD`: square or round, at the ends of a bend beside
  flat material and in corners where two bends meet.
- `SM_EXPORT`: writes only the flat blanks as DXF files, each from 0,0 in mm.
- Material and bend method are chosen apart. 52 materials by grade and temper
  (steel, stainless steel, aluminium such as 5052-H32 and 6063-T6, brass,
  copper), the blank's weight in kg with every method, and a warning when a
  bend is tighter than published for the grade. Sheet from 0.4 to 12 mm.
- The finished sizes of the bent part, beside the blank's and in the notes.
- Fixed: `SM_SETTINGS` and `SM_TABLE` did not keep what was filled in.
- New ribbon icons that follow the light and dark themes.
- Dimensions drawn on the blank (layer `BLANK_DIMS`): its size and where the
  bend lines lie. They stay out of the laser DXF and can be turned off.
- Works in Open CAD Studio 2026.52. `SM_UNFOLD` needs the version after it
  (plugin API 82, `solid.boundary@1`) and says so in an older one.

## 0.1.0

- `SM_FLAT`: flat blank of a press-brake part from its side profile (polyline
  or line; sharp corners or filleted arcs; outside, inside or centre-line
  dimensions), live flat length in the dialog, cursor preview while placing,
  bend lines on `BEND_UP` / `BEND_DOWN`, optional bend-zone lines and notes.
- `SM_BENDCALC`: bend allowance, deduction, setbacks and K-factor, updating as
  you type; bend or included angle.
- `SM_TABLE`: saves the active bend table as CSV to edit with measured values.
- `SM_SETTINGS`: material (DIN 6935 tables for steel, stainless and
  aluminium), K-factor, measured 90° allowance or deduction, or your own CSV
  table; remembered between sessions.
- AI tools `bend_calc` and `flat_length` for Open CAD Studio's automation bridge.

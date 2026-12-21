# Changelog

## 0.2.0

- `SM_UNFOLD`: flat blank of a bent 3D solid. Reads the thickness, the bends
  and their radii from the solid, carries holes and cut-outs along (layer
  `CUT_INNER`), stops bend lines at holes and notches, and gives the same size
  as `SM_FLAT` for the same part. Sharp corners take the shop's inside radius.
  Parts that cannot be laid flat are refused with the reason.
- New ribbon icons that follow the light and dark themes.
- Needs plugin API 82 (`solid.boundary@1`).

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

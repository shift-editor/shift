# ADR 0002: Round corners recognised from geometry

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Designers want Illustrator-style live corners: select an on-curve corner and a
small widget (a dot inside the corner) appears; dragging it rounds the corner.
Selecting a rounded corner shows the same widget, and dragging it changes the
radius down to zero, which restores the sharp corner.

Font sources (UFO, Glyphs, designspace) have no place to store a corner radius,
and a rounded corner changes point structure (one anchor becomes two anchors
plus two controls), which matters for interpolation across masters.

## Decision

- **No stored radius.** A rounded corner is recognised from geometry alone, by
  a strict rule: both flanking segments are straight lines, their extensions
  meet at a finite virtual corner V with correctly oriented tangents, the two
  setbacks |V−A| and |V−B| are equal within a scale-aware tolerance, and the
  cubic's controls match the canonical circular-arc approximation. Anything
  else (asymmetric rounding, hand-edited handles, near-parallel or zero-length
  edges, reversals) is "unsupported": no widget, never a silent reshape.
- **Math.** For interior angle α and setback d: radius r = d·tan(α/2); handle
  length h = (4r/3)·tan((π−α)/4).
- **Rust owns it.** Detection, eligibility, clamping, and the rounded topology
  live in `shift-font`. Detection is exposed through `shift-wasm` for
  synchronous per-frame use; rounding is a typed edit intent shared by the
  native and window engines. TypeScript owns pointer input, drawing, and the
  gesture lifecycle only.
- **Preview through `GlyphLayerEdit`.** No new draft system. The gesture holds
  one replaceable "round corner" request, replayed against the accepted base
  each frame; point ids are minted once per gesture and reused through commit.
  Finish commits once with one undo entry; a net-zero gesture records none;
  cancel restores the base.
- **Limits.** d_max = min(available incoming, available outgoing edge length),
  less any neighbouring fillet's setback, keeping a small straight span;
  r_max = d_max·tan(α/2). Dragging past the limit clamps.
- **Hit priority.** The widget is screen-sized, offset along the bisector,
  hidden when it cannot be separated from point and handle targets, and its
  drag (`CornerRadiusDrag`) consumes events before Selection, Resize/Rotate,
  BendCurve and Translate.

## Phases

1. Single master, convex and concave line–line corners: sharp ↔ round, cancel,
   undo/redo, save/reopen recognition. Disabled when the glyph has more than
   one master.
2. Limits: neighbouring fillets, degeneracy, edited-curve rejection, hit
   priority and zoom. Neighbouring fillets share an edge budget because an edge
   is measured to the neighbour's fillet end. The dot hides over a point only at
   rest, where it first moves to the largest clear offset along the bisector.
   The dot can jump across a blocked stretch when geometry or zoom changes; there is
   no hysteresis yet.
   Measured on a 2000-point contour, one `set_corner_radius` frame takes 0.06 ms
   on average (0.17 ms at worst) in release and 0.3 ms (1 ms) in debug, far under
   the 4 ms budget, so the per-preview contour clone and second recognition pass stay.
3. Multi-master: round corresponding corners in every master atomically, or
   refuse; never change topology in only one master.

Curve–line and curve–curve corners are deferred: their trimmed curves cannot be
recovered uniquely from the rounded outline.

## Consequences

Sources stay plain outline data and round-trip through every format. A rounded
corner that is later edited by hand loses its widget, by design. Restoring
arbitrary rounding would need stored provenance, which this ADR rejects for now.

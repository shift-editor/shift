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
3. Multi-master: the corner rounds in every drawing of its glyph atomically, or
   the edit is refused; topology never changes in only one drawing. As built:
   - **Targets.** Every layer from `Glyph::located_layers`, so brace and
     intermediate drawings and glyph-axis drawings take part with the masters.
     Each must match the edited layer completely (`GlyphLayer::match_with`, whose
     `point_for` gives the counterpart; point ids are per layer), line up with it
     point for point (`GlyphLayer::misalignment_with`, built on the checks in
     `check/outline.rs`: reordered contours, a reversed direction, or a start point
     another reading of the points would fit much better, which refuses even when
     the masters would still interpolate), recognise the corner, and have room to
     round. They must agree on sharp or rounded and on which way the contour turns.
     Anything else refuses and the dot is hidden (`Font::corner_targets`, read in the
     window through `EngineReads::corner_targets`). Nothing realigns silently.
   - **Radius.** The gesture's request is the edited layer's. The other layers follow
     its _accepted_ radius, so dragging past its limit changes nothing anywhere. From
     a sharp corner (original radius zero, never a ratio denominator) every layer
     takes the accepted radius, clamped to its own limit. From a rounded corner each
     layer keeps its own radius's ratio to the edited layer's, clamped to its own
     limit. The base is the layers as the gesture began, because the engine replays the
     request against it every frame, so nothing is carried from the previous frame.
   - **Uniform outcome.** Every layer's radius is planned first, and the result is all
     sharp or all rounded. A request that snaps to sharp in the edited layer, dragging
     to zero, or a resize that would snap in any other layer, sharpens every layer. A
     new fillet that cannot be held in some layer is refused, and so is any result that
     does not read back as planned; the gesture then keeps its last accepted frame.
   - **One intent.** `SetCornerRadius` is a font-level intent with the edited layer, its
     point, the radius, and one `CornerIds` set per layer, minted once per gesture. It
     loads every drawing of the glyph, edits copies of those drawings, and replaces them
     only when every layer succeeded, so one transaction gives one undo entry and a
     failure leaves every layer untouched.
   - **Preview.** `GlyphLayerEdit` opens the other drawings as companions: their bases
     restore, preview, cancel and finish together with the edited layer's, and a gesture
     that ends at its starting radius in every layer records nothing.
   - **Verdict.** The gesture checks that the drawings match and line up once, when it
     begins (`Font::corner_targets`, read for the dot), and each frame's intent carries
     that verdict (`SetCornerRadius::verified`), so a frame only reads the corner in each
     drawing. A verdict that no longer names exactly the glyph's drawings is ignored and
     they are checked again. The commit carries none: it checks the drawings as the font
     has them then, and refuses if they stopped lining up; shift-font's tests pin that
     recheck.
   - **Base change.** The radius policy is frozen at pointer-down: the other layers' radii
     come from the drawings as the gesture began, so a frame can only be planned against
     that base. When any other change reaches a layer the gesture holds (an edit from
     elsewhere, an echo, undo), the gesture ends rather than re-planning from the changed
     drawings: every held layer shows its base again, the changed one as the change left
     it, nothing is recorded, and the rest of the drag is ignored (`GlyphLayerEdit.isOpen`
     turns false and the tool abandons the gesture). The policy is not carried into Rust.
     If replaying any other edit on a changed base throws, `GlyphLayerState` shows what it
     showed before and keeps the base it had, so a cancel never restores the refused state.
   - **Loading.** `Font::corner_targets` and `counterparts` read the engine without loading
     the glyph, so the dot's computed stays pure; the editor loads the edited glyph into
     the engine in an effect (`editor.loadEdited`).
   - **Staging.** Each frame copies only the target layers, edits the copies, and swaps
     them in together (`Font::replace_layers`) only when every one came out as planned,
     rather than editing a copy of the whole font. Their identities move in the index by
     difference, leaving out the ones a layer keeps at either end of its order.
   - **Cost.** Measured through the whole gesture frame (pointer move to every layer
     shown, release wasm engine, vitest) on glyphs with ~2000-point contours, 180 frames
     after warm-up, `round-corners-frame-time.test.ts` (`SHIFT_BENCH_CORNER_DRAG=1`), frames
     back to back, median and worst: before, one master 2.2 ms (3.1–4.0 worst), two masters
     4.4 ms (5.4–6.0), four masters 8.7 ms (9.9–10.2); now one master 1.4 ms (2.7), two
     masters 2.4 ms (3.7–4.0), four masters 4.6–4.7 ms (5.7–6.6). The four-master worst
     exceeds the budget of 4 ms. Rust now takes 0.09, 0.17 and 0.35 ms of the one-, two- and
     four-master frames (shift-font, release, `corner_drag_frame_time_on_glyphs_of_several_masters`).
     The rest, about 0.9 ms for each drawing, is in the engine call outside the corner edit,
     which sends each changed contour to the window whole (2000 points as objects); that is
     the likely cost, not profiled further, and sending the changed points alone is the next
     step.
   - **Follow-up.** Repairing a mixed state (rounding the sharp masters of a glyph rounded
     in only one) is out of scope. Such a glyph no longer matches structurally, so it
     shows no dot until the masters are made compatible by hand.

Curve–line and curve–curve corners are deferred: their trimmed curves cannot be
recovered uniquely from the rounded outline.

## Consequences

Sources stay plain outline data and round-trip through every format. A rounded
corner that is later edited by hand loses its widget, by design. Restoring
arbitrary rounding would need stored provenance, which this ADR rejects for now.

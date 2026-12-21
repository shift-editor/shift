# shift-font

<!-- reviewed: 2026-11-18 review-every: 90d -->

First-class Rust font object model for Shift.

## Architecture Invariants

- **Architecture Invariant:** `shift-font` owns Shift authoring concepts and semantic validation, never format/compiler DTOs.
- **Architecture Invariant:** Stable IDs are identity. Names, tags, Unicode assignments, and coordinates remain editable authoring values.
- **Architecture Invariant:** Glyph-structure IDs are font-wide within their entity type. Contours, points, components, anchors, and glyph-layer guidelines are never addressed by a layer-qualified identity.
- **Architecture Invariant:** Ordered, identity-addressable authoring collections use `EntityList`. Its iteration, equality, and serialization preserve authored order; its private backing container is not part of the model contract.
- **Architecture Invariant:** Glyph creation is append-only. Undo uses `Font::pop_glyph` and succeeds only for the matching directory tail; arbitrary glyph deletion has no authoring intent. Batched undo therefore pops glyphs in reverse creation order without reindexing a CJK-scale directory.
- **Architecture Invariant:** Named instances own complete external locations but no source or geometry. Sources own design-space locations.
- **Architecture Invariant:** The default source is the required master origin at the axes' default location, not an arbitrary fallback. `DeleteSource` rejects both the default source and the last source; replacing the default requires a future explicit atomic operation that preserves a valid origin.
- **Architecture Invariant:** Mapping edits never rewrite external named-instance intent.
- **Architecture Invariant:** Authored source interpolation compiles and evaluates with the same Rust-derived `DesignNormalization`, never external axis bounds. Each `InterpolationBasis` transports each axis's design anchors (the design values at the user minimum, default and maximum); mapping edits invalidate glyph bases and source metrics. Independent mappings define those anchors as fontdrasil does, so normalized signs follow the user axis even when a mapping makes design values decrease; cross-axis mappings move locations within that design space.
- **Architecture Invariant:** Ordinary axis replacement preserves identity and never relocates dependents implicitly. Unmapped masters must stay within bounds and the default master at the replacement origin; mapped kind/range changes require explicit mapping authoring.
- **Architecture Invariant:** Fontdrasil exclusively constructs variation sample order, supports, and numeric deltas. `shift-font` exposes compiled `VariationBasis` and `AxisMappingBasis` values; TypeScript and transport layers only evaluate or translate them.
- **Architecture Invariant:** Authored metadata and font metrics are independent. Metadata edits replace the complete metadata snapshot without rewriting metrics.
- **Architecture Invariant:** UPM is font-global. Metric identities and semantic roles are font-owned; positions, overshoots, and optional technical metrics are authored on master sources.
- **Architecture Invariant:** Point removal never leaves empty contour records. Removing a contour's final point prunes the contour and its stable identity from the font-wide structure index.
- **Architecture Invariant:** `Font::apply_intents` stages the complete edit on a copy and emits one reversible `FontChangeSet`. Repeated writes to one scope coalesce to its first `before` and final `after` value; failure mutates neither the font nor its indexes.
- **Architecture Invariant:** `Font::apply_change_set` requires every current value to match its expected `before`, installs all `after` values on a copy, rebuilds indexes, and validates the complete target's persisted-state invariants before swapping it into place. Replay does not rerun intent-specific creation or update guards; undo is the same operation with an inverted changeset, not a separate inverse-intent path.
- **Architecture Invariant:** Changesets use domain-sized replacements. Collection order and the default source identity are part of their owning replacement; `impact()` and `entity_changes()` are derived consumer views, not swap change representations.
- **Architecture Invariant:** Component add, removal, decomposition, undo, and redo publish complete layer replacements so persisted dependency edges and derived projections remain synchronized with authored layer structure.

## Codemap

```text
crates/shift-font/src/
  ir/              -- font entities, IDs, axes, mappings, instances, glyph data
    collection.rs  -- semantic ordered identity collections
    font/change_set.rs -- atomic reversible changeset application and target validation
    font/glyph_axes.rs -- glyph axes on the font: unique ids and tags, range edits, rescale, layer locations
    font/glyph_swaps.rs -- glyph swaps on the font: which glyph text draws, checks, removal guard; component condition checks
    condition.rs   -- `Condition`, `ConditionRange`: where something applies, evaluated at a design location
    glyph_swap.rs -- `GlyphSwap`: where text draws another glyph in a glyph's place; never-used detection
    glyph_axis.rs  -- `GlyphAxis`, private tags, `AxisValueUse`, `GlyphAxisEdit`
    located_layer.rs -- `LayerLocation`, `Glyph::located_layers`: every drawing with where it sits
    variation.rs   -- external-to-design mapping evaluation
  intents.rs       -- atomic authoring intents and changeset derivation
  changes.rs       -- reversible replacements, impacts, and entity lifecycle views
  changes/compact.rs -- `CompactChangeSet`: a change set for sending, values-only layer changes as values (`FontChangeSet::compact`, `CompactChangeSet::expand`)
  layer_edit.rs    -- glyph-layer geometry mutations
  contour_edit.rs  -- whole-contour edits: delete points and reconnect (fit or gap), split a segment, line to cubic, close or join by ends
  corner.rs        -- round corners recognised from geometry (ADR 0002): `ContourShape::corner_at` reads sharp, round or unsupported with its radius and limit; `GlyphLayer::set_corner_radius` rounds or sharpens a line–line corner in one layer; `corner/glyph.rs` (`Font::corner_targets`, `Font::set_corner_radius`) does it in every drawing of a glyph or none, behind the font-level `SetCornerRadius` intent (a gesture checks the drawings once and hands each frame that verdict; the commit checks again; `Font::replace_layers` swaps the edited copies in together)
  curve_fit.rs     -- one cubic or quadratic fitted to a connected run of segments, for deletion
  point_arrange.rs -- transform, align and distribute selected points; shift a sidebearing
  svg_path.rs      -- contours from SVG path data, for authoring payloads and pasted SVG
  wire/            -- the shapes the bridge and the editor's WebAssembly carry to TypeScript: snapshots, layer values, `FontReplacement`, id parsing
  naming.rs        -- names for new glyphs and anchors: the name, or the name numbered `.1`, `.2`, ...
  interpolation.rs -- source compatibility, reusable bases, source values
  projection.rs    -- location-independent glyph payloads and resolved views; compiled anchors at a location
  composite.rs     -- component occurrences, anchor-aligned placement, and flattening
  anchor_attachment.rs  -- which components follow their anchors after an edit, and where to
  anchor_propagation.rs -- fontc's anchor propagation into composites, over plain data
  open_corners.rs  -- open corners erased as fontc erases them (`fontir::ir::erase_open_corners`), per contour for the canvas fill and across a glyph's masters for export
  positioning.rs   -- the generated features (kern, mark, mkmk, curs) applied to shaped runs over the live font
  drag_rules.rs    -- point-neighbourhood drag rules (handles follow anchors, smooth points stay smooth): pattern table, matching once per drag, positions per frame
  check.rs         -- read-only font checks: findings, codes, severities, options
  check/           -- designspace, outline (interpolation), health, kerning, coverage rules
  placed_blend.rs  -- decomposed component placement (mirror reversal, point pairing) and blending, over plain numbers
```

## Key Types

- `RunPositioning` (`positioning.rs`) -- applies one generated feature (`GeneratedFeature`: `curs`, `kern`, `mark`, `mkmk`) to a shaped run in logical order, the way a shaper applies the lookups export writes: kerning passes over `GDEF` marks (and kerns marks only next to their neighbour) and moves the first glyph's offset too in right-to-left runs; a mark sits on the base before it (`_top` on `top`, or a ligature's last `top_N`) and `mkmk` stacks it on the nearest earlier mark of its base; cursive joins hang from a word's last glyph right to left and its first left to right. It reads anchors and kerning through `PositioningFont`. Attached glyphs get final offsets directly, since there is no shaper attachment chain; a later authored lookup that moves a base does not carry its marks. **WHY:** the editor applies these over the live font so kerning and anchor edits show without recompiling the shaper font; the export check (`shift-backends/tests/text_layout_export.rs`) holds them to export
- `FontProjection::compiled_anchors` -- a glyph's anchors as export compiles them at the projection's location, components propagated in by `compiled_anchors`, memoized per projection; a glyph's `GDEF` class decides mark and ligature propagation

- `Font` owns glyphs, sources, axes, axis mappings, named instances, metadata, and font-level data.
- `EntityList` owns stable-ID lookup and authoring order for glyphs, contours, components, and future ordered entity collections.
- `FontMetadata` is the complete authored naming and attribution snapshot replaced by `UpdateFontMetadata`.
- `Replacement<T>` retains the expected original and replacement values for one authored scope. `FontChangeSet` groups those replacements into one atomic, invertible edit.
- `FontChangeImpact` identifies invalidated domain projections, including transitive coupling such as axes invalidating sources, mapping bases, and source metrics. `FontEntityChange` derives typed create/update/delete lifecycle events without treating collection reordering as entity updates.
- `SourceCollection` keeps ordered source snapshots and the authored default-source identity atomic.
- `SetLanguages` writes the tracked Hyperglot language ids to the font lib under `LANGUAGES_LIB_KEY` (`com.shift.languages`) and records a reversible single-key lib replacement; `Font::language_ids` returns `None` when the key is absent.
- `Axis` has stable identity, an external/internal role, a continuous or discrete kind, and optional external/user-space value labels.
- `AxisLabel` has font-wide stable identity so UI rows and later instance recipes survive renames and reordering.
- `AxisMapping` owns an ordered set of mapping points. Independent mappings transform one external axis; the optional cross-axis group maps one design-space location to another.
- `ExternalLocation` and `DesignLocation` are serde-transparent nominal wrappers around `Location`. Mapping accepts only the former and interpolation/projection accepts only the latter.
- `NamedInstance` is an explicit named product preset at a complete external location. It owns no source, layer, or compiler representation.
- `MetricDefinition` gives one metric row stable identity and a standard or custom semantic role.
- `Source` is an editable designspace position with a name, location, complete metric values, and optional technical metrics.
- `SourceMetricInterpolation` owns metric identity, optional technical-field participation, variation regions, and delta ordering for source-owned metrics.
- `Glyph` is a glyph concept identified by `GlyphId`.
- `GlyphLayer` is authored editable data for one drawing of a glyph: exactly on one source, or at a `LayerLocation` of its own (`GlyphLayer::located`). Per-source lookups (`layer_for_source`, `masters_with_layers`, the source index) see only layers exactly on a source.
- `GlyphAxis` is an axis only one glyph varies along, with a stable `AxisId` in the font's axis namespace, a name, a continuous range and a tag. Ids and tags are unique across font axes and every glyph's axes.
- `LayerLocation` is where a drawing sits: an optional base source plus sparse coordinates on font axes, the glyph's own axes, or both, in each axis's own units.
- `LibData` and recursive `LibValue::Dict` use ordered maps so equal domain values serialize deterministically.
- `GlyphEntityId` gives `FontIndex` one typed set for contour, point, component, anchor, and guideline identity.
- `VariationBasis` is the source-neutral Fontdrasil output: normalized regions paired with numeric `VariationDelta` vectors.
- `InterpolationBasis` combines sample identities (`InterpolationSample`: a real `SourceId`, or the `LayerId` of a drawing located off the sources) with a `VariationBasis` whose vectors produce sample weights; it never contains glyph coordinates or metrics, and never invents a `SourceId`. Font-wide bases (metrics, kerning) sample only sources.
- `AxisMappingBasis` combines mapping input/output identities with a `VariationBasis` whose vectors produce output adjustments in design units, added to the input value. Inputs are normalized over the user axis; outputs are not, because design values can lie outside the user range (a default at the axis end with stem-width design values).
- `AxisRange` is the one minimum/default/maximum → `-1..=1` rule, and it is fontdrasil's: `normalize` and `denormalize` go through a `CoordConverter` built from the three anchors, so Shift and fontc normalize alike, reversed ranges and out-of-range extrapolation included. `AxisKind::normalize` clamps a user value to the axis range first, as a font's `fvar` does; the source projection and the atlas axes call `AxisRange` directly. `DesignNormalization` holds an axis's design anchors as an `AxisRange` plus the converter built once, because region evaluation normalizes through it for every support. `normalize` treats values within a relative `1e-9` of the default, `0`, or `±1` as exactly those, because mapped anchors carry rounding error and the variation model only recognises an exact default; region evaluation clamps normalized coordinates to `-1..=1`. `Font::design_normalization()` derives the anchors from compiled independent mapping bases at the axis's user minimum, default and maximum, and keeps unmapped and internal ranges as authored.
- `Font::static_instance` / `Font::static_at` evaluate the font at one location into a font with one master and no axes, for static binaries: glyphs through `GlyphInterpolation` (a glyph without a model keeps its fallback layer), source metrics through `SourceMetricInterpolation`, and kerning through `KerningBlend`. Kerning keeps its groups: each authored pair takes `KerningBlend::pair_value` (a master's own value, else the group pair compilers fill it with), and a glyph pair whose compiled value those pairs do not reproduce gains its own pair. A glyph whose swap holds there takes the swap's layer under its own name and code points, components of it are decomposed first (a component never draws a swap), and the static font has no swaps; kerning stays the glyph's own.
- `GlyphInterpolation` combines a reusable basis with one glyph's compatible authored source values. The glyph's default-source layer owns topology when present; otherwise a deterministic master-backed reference layer allows sparse glyph interpolation.
- `LayerMatch` derives cross-layer contour, point, anchor, and component identity mappings for structurally compatible layers; `LayerMatch::counterparts` maps a list of reference ids to their `Counterparts` in the target, or none for an incomplete match. `LayerDifference` retains ordered structural evidence for incompatible layers.
- `GlyphProjection` is a compact location-independent glyph payload: shared fallback layers, optional compatible interpolation, an optional decomposition basis, exact-source topology exceptions, `GlyphComponents`, and transitive component identities.
- `GlyphProjectionSet` is an immutable, read-scoped projection table for requested roots and their transitive components. It prepares each glyph once and reuses interpolation bases keyed by ordered compatible source identities; callers discard it after the current read or compilation.
- `GlyphComponents` is the ordered, cycle-pruned component occurrence list for one root glyph. Every `ComponentGlyph` carries its full `ComponentId` ancestry, and its zero-based slot within the immediate parent layer. The ancestry identifies the authored occurrence; the parent-local slot correlates numeric transforms across compatible source layers whose corresponding components have different authored IDs.
- `FontProjection` is a read-only, location-bound view that reuses resolved component layers across one or many glyph requests.
- `Finding` names one `Check` (stable code such as `I004`, kebab-case name, fixed `Severity`) with the glyph, master, and contour it concerns. `Font::check`/`Font::check_with` run every check over a font; `Font::check_glyph` runs the per-glyph checks cheaply enough to follow edits. `CheckOptions` adds the opt-in character-set and monospace checks.
- `ResolvedGlyph` is derived, flattened geometry plus x advance. An existing blank glyph resolves to an empty contour list; a missing glyph resolves to `None`.
- `Contour` and `Point` describe outline geometry inside a glyph layer. Quadratic path conversion preserves one off-curve control and a `PointType::QCurve` endpoint rather than reducing the endpoint to `OnCurve`.

## Identity

Stable IDs are identity. Names and Unicode values are editable metadata.

- `GlyphId` identifies a glyph.
- `SourceId` identifies a source.
- `AxisId` identifies an axis independently of its editable tag and name; locations address axes by this ID.
- `LayerId` identifies a glyph layer: the authored data for one glyph at one source.
- `ContourId`, `PointId`, `ComponentId`, `AnchorId`, and glyph-layer `GuidelineId` identify one authored node anywhere in the font; authoring operations mint them rather than accepting user-chosen values.
- `AxisMappingId` identifies a font-owned mapping independently of its editable name.
- `AxisLabelId` identifies an axis value label independently of its editable name or position.
- `NamedInstanceId` identifies an explicit product preset independently of its editable name and location.
- `MetricId` identifies an authored metric row independently of its editable name, order, and source-local values.

An id is its prefixed random text everywhere it crosses a boundary: the store, the wire, WebAssembly and the bridge. Font-level ids (`GlyphId`, `LayerId`, `SourceId`, the axis, instance, kerning group and metric ids) are interned in memory: each distinct text is held once per process, and every copy of the id points at it, so they compare and hash by address and order by text. Interned text is never freed, which is why the ids minted per contour, point, component, anchor and guideline own their text instead.

## How it works

- Own font authoring data structures such as `Font`, `Glyph`, `GlyphLayer`, `Contour`, `Point`, `Source`, and `Axis`.
- Keep object-level mutation behavior near the objects it mutates.
- Provide model-native helpers for layer editing, component resolution, variation behavior, axis mapping evaluation, and geometry-derived behavior. `Font::replace_glyph_layers` retains previous layers through cheap `Arc` references, validates a complete hydration/eviction batch into one `HashSet<GlyphEntityId>`, moves that set into the final index, mutates uniquely owned fonts in place, and preserves shared snapshots through copy-on-write.
- Own canonical glyph, source-metric, and axis-mapping variation-model construction. Fontdrasil constructs every sample order, support region, and delta vector; consumers evaluate the resulting bases without reconstructing them.
- Stay independent of TypeScript, NAPI, and bridge DTOs.

`Font::glyph_interpolation(glyph_id)` builds compatible source values over an `InterpolationBasis`. The glyph's default-source layer defines structural topology when it exists. Sparse glyphs without that layer choose their most structurally complete master as the reference layer. When two compatible masters bracket the normalized default on one axis, the basis derives a virtual default contribution from them; more complex underdetermined layouts use the documented static fallback. The basis depends only on axes and ordered source locations, so the same mechanism can interpolate other numeric domains without copying glyph concepts into them.

`GlyphLayer::match_with(target)` is the source of truth for cross-layer entity matching and hard structural compatibility. The receiver is the reference layer. It compares contours, points, anchors, and components in authored order and never sorts them. A complete `LayerMatch` maps each reference entity ID to the target ID in the same structural slot; an incomplete match exposes ordered `LayerDifference` diagnostics but no entity mappings, preventing partial structural edits. OpenType requires corresponding outlines to have the same contour and point structure, and `gvar` addresses composite components by their ordered component index. Shift therefore treats the ordered base-glyph sequence as structural. Per-layer entity IDs remain local authored identities rather than cross-source identities. See the [OpenType Font Variations overview](https://learn.microsoft.com/en-us/typography/opentype/spec/otvaroverview), the [`gvar` composite processing rules](https://learn.microsoft.com/en-us/typography/opentype/spec/gvar#point-numbers-and-processing-for-composite-glyphs), and [fontTools interpolatability diagnostics](https://fonttools.readthedocs.io/en/latest/varLib/interpolatable.html).

Coordinates, advance width, smooth flags, anchor positions, and component transforms are interpolated values, not structural compatibility. Matching anchor count, names, and order is currently a Shift-specific restriction because anchor positions share the ordered glyph interpolation vector; OpenType `gvar` and fontTools do not define source-anchor compatibility. `gvar` varies component placement rather than scale, rotation, or skew, so compilers decompose a glyph whose own components change those between its masters and interpolate the placed outlines. Shift previews such a glyph the same way (`projection/decomposed.rs`). `GlyphProjection::decomposition()` returns a basis over the glyph's masters and every master of the glyphs its components draw, because a component's intermediate master still shapes the decomposed outline. `Font::decomposition(glyph_id)` returns each basis master's outline split into one part per component occurrence; at a basis master the components are placed by that location's transforms, and a mirrored placement reverses its contour while keeping the start point, which decides how points pair between masters. Between basis masters, `FontProjection` blends those parts with the basis weights. Component occurrences keep their identity throughout, and a glyph whose components vary only in offset resolves exactly as before. Quality warnings such as contour order, wrong start point, and kinks are separate from this hard structural result.

`Font::glyph_projection(glyph_id)` preserves the preferred fallback, compatible interpolation, incompatible authored source topology, and Rust-owned component relationships without resolving a location. `Font::glyph_projection_set(glyph_ids)` applies the same semantics to a batch while preparing each requested or transitively referenced glyph once and sharing equal source-location bases. Authored fallback and exact-source layers remain `Arc`-shared; only derived interpolation values are owned by the projections. Each glyph in the component closure resolves independently at the shared root location: exact master, then interpolation, then static master fallback. Layer-only/background sources never supply projection geometry. A renderer can retain this compact payload and combine its basis with current authored source signals. No arbitrary location result is persisted, and projection sets must not survive authored edits.

`Font::source_metric_interpolation()` combines the same coordinate-independent basis with complete master-source metric vectors. Optional technical fields participate only when every master authors them, so interpolation does not invent sparse values.

`Font::axis_mapping_bases()` compiles authored independent and cross-axis mappings through Fontdrasil. `map_location` and `map_location_with_bases` are the only external-to-design boundaries: external locations evaluate independent bases first, then cross-axis bases against the independently mapped location, and the resulting `DesignLocation` must not be mapped again. Raw mapping points remain authoring data and never become renderer evaluation input. Output parity does not authorize another language or bridge layer to reconstruct the same model.

`Font::projection(location)` expects an internal authoring location. Apply external axis mappings before constructing it. Resolution prefers an exact authored layer, then compatible interpolation, then the default or preferred fallback. A globally authored source with no glyph layer is not blank by definition: it uses interpolation/fallback while remaining non-editable at that source. Component branches resolve independently at the same location and are flattened through the same `GlyphComponents` semantics exposed to renderers.

## Glyph axes and located drawings

A glyph's design space is the font's axes plus its own (`Font::glyph_space_axes`, `Font::glyph_space_normalization`). Every drawing is a sample in it: `Glyph::located_layers` yields the layers exactly on masters, then the located layers, and `Font::glyph_interpolation` builds one fontdrasil basis over all of them. A glyph source on a glyph axis (`dot` at Spread 100) and a glyph-specific intermediate on a font axis (a Glyphs brace layer, `H` at Bleed 50 with no base source) are the same thing and take the same path.

- **Values are in each axis's own units**, never normalized: layer coordinates and component locations.
- **A component sets its base glyph's axes through `Component::location`.** Only font axes are inherited (`ComponentInheritance::base_location` drops every other coordinate of the parent location): a glyph axis a component doesn't set is at its default, even when the location being drawn sets it. `ComponentLocationFill` fills an unset glyph axis with its default through `InheritedValues`.
- **Range edits never move a value.** `Font::edit_glyph_axis` takes a `GlyphAxisEdit`: `Range` refuses a range that would leave a drawing coordinate or a component location outside it, listing them as `AxisValueUse`s; `Rescale` maps every stored value piecewise-linearly per side of the default, the glyph's drawings and every component in the font that sets the axis; `Remove` refuses while any value is stored; `Tag` keeps tags unique.
- **A drawing must sit in its glyph's space:** its glyph-axis values inside their ranges, and no other drawing at the same location (`Font::insert_glyph_layer`, `Font::set_layer_location`).
- **A component may set only font axes and its base glyph's own axes** (`Font::check_component_location`, run by `SetComponentLocations` and `ReplaceGlyphLayerContent`): another glyph's axis is `CoreError::ComponentLocationOffSpace`, an axis the font has nowhere `AxisNotFound`, and a glyph-axis value outside its range `AxisValuesOutsideRange`.
- **Intents** (`intents/glyph_axis_intents.rs`), each one undo step: `CreateGlyphAxis` (caller-minted `AxisId`, tag from the name when omitted), `EditGlyphAxis` (any `GlyphAxisEdit`, including `Name`), `CreateLocatedGlyphLayer` (an empty drawing at a base source or none plus coordinates), `SetGlyphLayerLocation` (move a drawing, content and id kept) and `DeleteGlyphLayer`. A glyph-axis edit replaces its glyph whole and records each layer whose component it rescaled. Range, rescale and remove edits read every component that draws the axis's glyph, so they name their glyph through `FontLevelIntent::composites_read` and the engine loads those composites first. **Removing an axis in use is refused** (`GlyphAxisInUse`, listing every drawing and component that sets it) rather than dropping the values: the caller removes or moves them first.
- **A layer's place is its `LayerLocation`, nothing else.** `GlyphLayer::source_id` is that location's base, `None` for a layer placed by coordinates alone; no source is kept only to file a layer under. A per-source read of such a layer (its structure, bounds) uses `Font::reading_source_id`, the base or else the default source; per-source questions about it (sidebearings, metrics keys, anchor alignment) have no answer.
- **Export compiles them.** Located drawings are glyph sources at their own locations, and glyph axes compile to hidden axes tagged by position in the glyph (`V000`, `V001`, ...), shared across glyphs; their own tags stay in the document. See shift-backends' DOCS.md.
- **They serialize with the font.** `Glyph::axes` is a named field, and `LayerLocation` takes the layer's old source-id field: a layer exactly on a source writes the bare id there, so stored payloads keep their bytes (see shift-store's outer payload contract). Change sets and the bridge's font directory carry both.
- **Read by the editor and compiled by export.** Editor snapshots and glyph records (`wire::GlyphLayerSnapshot`, `GlyphLayerRecord`) list every drawing from `Glyph::editor_drawings`: those on masters, then the located ones, each with the source a per-source read of it uses and, for a located one, its `base_source_id` and `coordinates`. A record also carries the glyph's own axes. A glyph's basis crosses as `wire::InterpolationBasis::of_glyph`: over its sources when every sample is one, or with no source ids when a sample is a located drawing, which the editor evaluates as sent over its design normalization, glyph axes included; `wire::GlyphSourceValues` names each sample by its source or its layer. `MaterializeLocatedGlyphLayer` adds a drawing at a location with what the glyph draws there. The compiler snapshot reads every located layer through `Glyph::located_layers_on`, which takes the masters without the font.

## Conditions, glyph swaps and component conditions

A `Condition` is a conjunction of `ConditionRange`s, each an inclusive range on one axis (`min`/`max`, either open), all of which must hold; an empty condition always holds. An axis is a font axis or a glyph axis, named by its `AxisId` (the two share one namespace). Values are in each axis's own design units, as source locations, layer coordinates and component locations are; an axis a location doesn't name is at its default. `Condition::holds_at(location, axes)` evaluates it and `Condition::check_well_formed` checks its ranges; a range on an axis the given space lacks doesn't hold. Its ranges sit behind constructors (`Condition::all`, `Condition::always`) so other forms (any of, not) can join later without changing callers.

- **A swap draws another glyph in a glyph's place where text draws it.** `Glyph::swaps` is an ordered list of `GlyphSwap { id: SwapId, condition, glyph: GlyphId }` (`dollar.heavy` is a swap of `dollar`). `Font::drawn_glyph_at(glyph, location)` ("which glyph is drawn for this glyph here") takes the first swap whose condition holds and returns its glyph, else the glyph itself, as a designspace rule or an `rvrn` substitution does. One step: a swap glyph's own swaps are not applied. Conditions read font axes only, since a glyph is swapped before any component location exists.
- **A glyph drawn as itself is swapped; a component is not.** Wherever a glyph is drawn at a font location as itself, it draws its swap: text layout (`shift-text`'s `LayoutFont`) asks every per-glyph question (advance, outline bounds, anchors, kerning) of the glyph drawn for each text glyph and names the drawn glyph in the finished layout; previews and glyph tiles draw through `FontProjection::drawn_glyph`, which keeps the requested glyph's id with the swap's outline and advance; and the glyph open for editing is drawn as its swap where one holds, which the editor asks the engine for (`EngineReads.drawnGlyph`; the canvas and the edit target follow it in the editor, still to come). `FontProjection::glyph` is the glyph itself, so a component of `dollar` draws `dollar`, as export does. `Font::swap_glyphs_of` lists what a reader drawing glyphs must load besides them; `Font::subset` keeps them.
- **Swaps are checked when a glyph is added or replaced** (`Font::insert_glyph`, change-set targets): `SwapIsItself`, `GlyphNotFound` for a missing swap glyph (so a swap glyph is added first), `SwapConditionOffFontAxes`, a condition's own `ConditionRangeReversed` / `ConditionValueNotFinite`, and `DuplicateSwapId` (swap ids are unique in the font, held in a `FontIndex` unique index). Replacing the axes rechecks every glyph's swaps.
- **A glyph that is another glyph's swap can't be removed** (`GlyphIsSwap`), by `Font::pop_glyph` or a change set: the swap is never dropped silently. `FontIndex` keeps the glyphs each glyph is a swap of, so the check needs no scan.
- **A component condition says where a component draws.** `Component::condition` is evaluated at the coordinates the glyph it is placed in (its parent) is drawn at, after the parent's own inheritance and before the component's own location applies, as skrifa's VARC reader does (`outline/varc/mod.rs`, `draw_glyph`: `component_condition_met` reads `current_coords` before `component_coords`). So a condition never sees an axis value the component itself sets, and it may read only axes the parent draws along: font axes and the parent glyph's own axes, not the base glyph's (`Font::check_component_condition`: `ComponentConditionOffSpace`, `AxisNotFound`), checked on `insert_glyph`, `insert_glyph_layer`, `ReplaceGlyphLayerContent` and change-set targets. A parent drawn at a location another component sets (`T` drawing `mid` at Weight 800) passes that location on. `FontProjection::draws` is the one place this rule lives. A component whose condition fails draws nothing, propagates no anchors and lends no anchor to a later component, but keeps its outline parts (empty) so parts still line up with `GlyphComponents` occurrences. The advance is the layer's, unaffected.
- **Editing them (intents).** `SetGlyphSwaps` replaces a glyph's whole list, `AddGlyphSwap` inserts one at a position (last by default), and `EditGlyphSwap { swap_id, edit }` replaces a swap's condition or glyph, moves it (`GlyphSwapEdit::Move`) or removes it, finding its glyph through `Font::swap_owner`; each goes through `Font::set_glyph_swaps`, so every check above applies, plus `SwapPositionOutOfRange` and `SwapNotFound`. A condition on an axis the font has nowhere is `AxisNotFound`. `SetComponentCondition { layer_id, component_id, condition }` sets one component's condition in **every drawing of its glyph**: the counterparts are the components at the same position in each drawing whose components draw the same glyphs in the same order (a drawing whose components differ is left alone; it doesn't interpolate anyway). A component exists in every master, so where it draws is the same in all of them, as a VARC record's condition is.
- **Never-used swaps.** `never_used_swaps(swaps, space)` lists the swaps that never win in the box `Font::design_normalization` bounds (each font axis between the design values of its user minimum and maximum): their condition holds nowhere in it (`NeverUsedReason::OutsideAxes`), or earlier swaps together cover its whole region (`Covered { by }`). Every condition is a box, so cutting each axis at the boxes' ends into points and open spans and testing one location in each piece is exact; discrete axes count as continuous. `Font::never_used_swaps(glyph)` wraps it, and `check` reports it as `A001`. `Glyph::conditional_components` lists the components that carry a condition in any drawing, by position; `check` warns about each as `A002`, because export refuses them (fontc 2.0.1 has no place for a component condition). A font with swaps whose feature code writes its own `variation rvrn` block is `A003`: export compiles swaps as `rvrn` feature variations too, and a shaper applies only the first record that holds, so where a swap's region and the block's condition set overlap one of them is dropped (a font with `dollar` → `dollar.bled` from Bleed 70 and a hand-written `variation rvrn` swapping `cent` where Width ≤ 70 drew `dollar cent.bled` at Bleed 100, Width 60). `Font::with_component_conditions_drawn_at(location)` replaces every glyph that reads a component condition, through its components too, with its outline there as `FontProjection::glyph` draws it, so a preview drawn only at that location (the app's specimen) compiles without them.
- **Condition text** (`condition_text.rs`, `ConditionSpace` from `Font::condition_space(glyph)`) reads and writes one range per text, as the editor's chips and the CLI's `--when` do: an axis by tag or name, then `700` / `>=700` / `≥700` / `700+` (from), `<=80` / `≤80` (up to) or `400-600` / `400–600` (both). Values are in user units on external font axes and are mapped through the axis mappings (`map_location_with_bases`, each other axis at its default) into design units; a decreasing mapping swaps the sides. Internal axes and glyph axes have no mapping and are written as stored. `format_range` writes `Weight ≥ 700`, `Weight ≤ 80` or `Weight 400–600` (by name or by tag, `AxisNaming`), which parses back to the same range.
- **Serde.** `Glyph::swaps` and `Component::condition` are named fields skipped when empty, so glyphs and components without them keep their bytes. `Component` crosses `pack` with its condition.

## Boundaries

TypeScript-facing wire contracts live apart from the domain model, in `wire` (`shift_font::wire`); the napi twins of those that still cross as napi objects live in `shift-bridge` (`wire_napi.rs`).

`wire` may translate native bases, source values, and projections into transport DTOs, but it must not rebuild source samples, define value ordering or topology compatibility, or evaluate variation models.

`shift-font` should not perform SQLite persistence or define a durable binary encoding. Canonical document and recovery reads, writes, MessagePack encoding, compression, and compatibility policy belong in `shift-store`.

`shift-font` should not own Electron, NAPI, or editor state. The TypeScript editor owns UI interaction, selection, hover, camera, tools, and command history.

`shift-font` should not expose Designspace records, fontir values, OpenType name IDs, Fixed 16.16 coordinates, or `avar`/STAT DTOs. Backends derive those interchange and compiler shapes from Shift's authoring concepts.

## Editing Shape

Mutations should live on the model object being mutated:

```rust
layer.add_empty_contour();
layer.add_point_to_contour(contour_id, x, y, point_type, smooth)?;
layer.remove_points(&point_ids)?;
layer.add_component(component);
layer.remove_component(component_id);
layer.apply_bulk_node_positions(updates)?;
```

Transport and workspace layers should pass stable identity to find the model object, then call these methods. They should not introduce hidden native edit sessions.

## Workflow recipes

### Adding a new authoring intent

1. Add the variant to `FontIntent` in `crates/shift-font/src/intents.rs`. Layer-scoped intents carry a `LayerId`; extend `FontIntent::layer_id()` and `required_layer_ids()` so `shift-workspace` can acquire the complete layer read set before applying.
2. Implement the staged mutation branch in `Font::apply_intents`, delegating the actual edit to the owning model object (`GlyphLayer`, `Font`, or `Source`). Existing metadata, collection, glyph, and layer scopes are compared and coalesced automatically.
3. If the intent introduces a new authored scope, add one coarse reversible `FontChange` variant, include it in `Font::apply_change_set`, and teach `shift-store` to persist that replacement. Do not add workspace-specific inverse state or replay logic.
4. If the renderer needs identity synchronously, accept caller-minted IDs through a seed struct such as `PointSeed` rather than returning Rust-minted IDs after the fact.
5. Derive `Pack` on the payload behind the `pack` feature (`#[cfg_attr(feature = "pack", derive(pack::Pack))]`), and on any value it carries; the window's engine and the native workspace both receive it as is, and its TypeScript type is generated from it. A value whose TypeScript name would clash with one of `wire`'s records takes a `#[pack(rename)]`, as `Axis` (`FontAxis`) does.
6. Verify apply/invert round trips and stale-origin atomicity in `shift-font`, persistence in `shift-store`, and undo/redo in `shift-workspace`.

### Adding a glyph-layer geometry mutation

1. Add the method to `GlyphLayer` in `crates/shift-font/src/layer_edit.rs`, next to `add_point_to_contour` and `remove_points`. Return `CoreResult` for anything that can reference missing identity.
2. Never leave an empty contour record behind: follow `remove_points`, which prunes emptied contours and returns the pruned `ContourId` values so the font-wide structure index stays consistent.
3. Bulk position paths take `BulkNodePositionUpdates` flat ID/coordinate slices; validate coordinate length against the ID count before mutating anything so a malformed batch never half-applies.
4. Verify: `cargo test -p shift-font`.

`ReplaceGlyphLayerContent` replaces advance, contours, anchors, and components in one structural edit. `GlyphLayer::replace_content` validates local identity uniqueness and finite values before mutation; the intent validates font-wide identity and component references before installing the replacement. Layer identity, source binding, height, guidelines, and library data survive. The workspace acquires the target layer and any supplied component bases before validation and records exact pre/post snapshots for undo/redo. Replacement emits a component-specific change even when the new component list is empty, so removing drawing content also removes durable dependency edges.

Component authoring uses `AddComponent`, `SetComponentTransforms`, `RemoveComponents`, and `DecomposeComponents`. Add creates a direct reference with caller-minted identity, translated so its first `_name` anchor meets the most recently placed matching `name` anchor among earlier siblings at the same source (`composite::anchor_aligned_offset`); without a match the transform is identity. Transform replacement validates all direct component identities before mutating and records one values-only layer replacement. Decomposition replaces selected direct references with fresh local contours, recursively flattening each selected subtree at the target layer's source location after component transforms are resolved.

**Architecture Invariant:** A component transform is its absolute placement within the parent layer, as in UFO, Glyphs, and compiled fonts. Resolution, rendering, and export never re-derive placement from anchors. WHY: imported sources already store anchor-aligned positions, so composing anchor alignment at render time double-offsets every imported mark and makes canvas geometry disagree with exported fonts.

Anchored components follow anchors at edit time instead (`anchor_attachment`). Each component records a `ComponentAlignment`: `AddComponent` records `Anchored` when anchors placed it and `Free` otherwise, an intent that moves a component by hand records `Free`, and `SetComponentAlignment` records either, anchoring placing the component on its anchors at once. `Unset`, what components stored before alignment was recorded decode to (imported sources included), counts as anchored while the placement is exactly the anchor-aligned translation `AddComponent` would give it, and is recorded as `Anchored` once it follows. After every intent set, `apply_intents` places each anchored component of the touched layers, and of every layer built on a glyph whose anchors the set changed, again from the new anchors, in component order, so marks stacked on a moved mark follow it; the moves and recorded alignment join the same changeset and undo step, an alignment change counting as structural. The rule itself (`follow_anchors`) and anchor propagation (`compiled_anchors`) take plain data, not font types, so the editor runs the same code through `crates/shift-wasm` to show composites following a dragged anchor before the edit lands; export checks `compiled_anchors` against fontc for every glyph at every master. The workspace acquires every composite built on a layer whose anchors may change (`FontIntentSet::layers_with_anchor_edits`), with its other components, before applying. Readers don't take an anchored component's stored transform as its placement: `FontProjection` (outlines and compiled anchors), the canvas and export place it from anchors read where each glyph is drawn (`anchored_placements`, the same rule with no edit in progress), so a mark whose location is set elsewhere sits on its anchor there, and marks stacked on it follow. Export compiles each master's derived placement (`Font::glyphs_with_derived_placements`). The stored translate is what edit-time following last wrote; derived anchored placement retires it.

A component can also draw its base glyph somewhere other than where its glyph is drawn: its `location` sets axes for the base glyph, in design units, and its `inheritance` says where the rest come from, the glyph's current location (`Parent`, the default) or the font's default location (`Font`, VARC's `RESET_UNSPECIFIED_AXES`). `SetComponentLocations` sets both, one location and inheritance per component, replacing what each had. Location values interpolate: they follow every component transform in a layer's interpolation values, component by component and axis by axis in axis order, and `ComponentData.location_axes` names the axes so a reader can find them. `SetComponentLocations` writes only the layers it names: a component stores only the axes the designer set on that source. Masters may differ in which axes a component sets and in its inheritance and still interpolate, because interpolation fills them in at read time and never writes them (`ComponentLocationFill`, `interpolation/filled_locations.rs`): where another master's matching component (by position) sets an axis this one doesn't, this one counts as inheriting it there, at the master's own location on that axis for `Parent` or the axis default for `Font`; where the masters' inheritances differ, each component is filled on every font axis applying its own inheritance. The interpolation's reference layer, and so a projection's fallback, carry the filled axes, and each source's interpolation values are its filled layer's. Materializing a layer at a source from those values (`MaterializeGlyphLayer`, as the editor does when a sparse source is selected) reads them with the filled axes (`GlyphLayer::apply_read_values`), then stores only the axes a component already set and the filled axes whose value differs from what it inherits there, so the new layer draws where interpolation put it without storing axes it would inherit anyway. Compatibility (`LayerMatch`) ignores locations; D5's rule applies to these resolved values. `FontProjection` draws a base glyph a component moves through a projection at that location, so the canvas, `resolve_layer` and decomposing a component show it where it draws. Export fills each master with the same `ComponentLocationFill` and writes the components as variable components (shift-backends' `shift2fontir`): decomposed at their location by default, or kept in a `VARC` table with `VariableComponents::Varc`.

## Gotchas

- Bulk coordinate buffers are interleaved `x0, y0, x1, y1, …` in font units. A coords slice whose length is not exactly twice the ID slice fails validation up front — no partial application, but also no silent truncation.
- `remove_points` returns the `ContourId` values of contours it pruned. Callers caching contour identity (selection, hit-testing, snapshots) must consume that return value; assuming a contour survives point removal is wrong.
- `ExternalLocation` and `DesignLocation` are deliberately incompatible. `from_untyped`/`as_untyped` exist only for serialization boundaries — using them to shortcut a conversion silently skips axis mapping. Never feed an already-mapped `DesignLocation` back through mapping; mapping is not idempotent.
- Cross-source component correspondence is the ordered slot, not `ComponentId`. Compatible layers may use different component IDs in the same slot, so sorting a layer's components or joining on ID across sources silently breaks `gvar`-style compatibility.
- `GlyphProjectionSet` is scoped to one read or compilation. Holding one across an authored edit yields stale geometry with no error — nothing invalidates it for you.
- A source with no layer for a glyph is not an empty glyph: it resolves through interpolation or fallback and is simply non-editable at that source. Only an authored empty layer means blank.
- Never select the first remaining source after default-source deletion. Designspace defaults are location-defined, and Shift compilation requires the identified default to remain a master at the normalized default location; unsupported deletion must fail before mutation.
- Anchor count/name/order compatibility is a Shift-specific restriction (anchor positions share the glyph interpolation vector). Do not assume fontTools or OpenType define it when relaxing or tightening compatibility rules.

## Verification

```bash
cargo fmt --all --check
cargo test -p shift-font
```

## Related

- `shift-store` -- canonical SQLite `.shift` documents and recovery persistence.
- `shift-workspace` -- mutation, ledger, and source/store coordination.
- `shift-backends` -- import and compiler adapters.
- `wire` -- transport DTO projection (`src/wire/`).

# Editor

<!-- reviewed: 2026-11-01 -->

Central orchestrator for the canvas-based glyph editing surface, wiring viewport transforms, selection, rendering, hit testing, and tool management into a single facade.

## Architecture Invariants

**Architecture Invariant:** The React canvas receives host-owned context-menu behavior as an optional callback. Omitting it disables the native menu without changing canvas interaction; the canvas module never imports the desktop host bridge.

**Architecture Invariant:** `Editor` is a facade -- it delegates viewport, hover, rendering, and tool dispatch to named subsystem objects. Tools receive `Editor` directly but must not reach into private managers. Its immutable `sessionMode` defines editing and persistence capability: preview is read-only, memory is locally editable without persistence, and workspace is durably editable. In preview, tools run as in a document (hover, selection, marquee, double-click opening a glyph or a component's base) and the font refuses every change: the editor makes it read-only (`Font.refuseEdits`), so a layer edit sends nothing and the editor emits `previewMutationAttempted` instead (`EditGate`), once per action. Main keeps Edit commands disabled in preview. Authored-layer resolution remains the final mutation boundary in editable sessions.

**Architecture Invariant:** The document's scene lives in the window's editing engine, beside the font (shift-engine's `Scene`), not in TypeScript. `Scene` is the editor's API over a `SceneDocument`: in a workspace the engine (`WorkspaceEditCoordinator.scene`), whose scene edits are engine intents in the one undo history and are persisted as rows as they are made; in a preview or in-memory session a `SessionScene` holding the same Rust scene in `@shift/wasm`, with nothing persisted and no scene undo. Reads come from the document once per scene change (`revisionCell`, the engine's `revision("scene")`), keeping each node's object while it is unchanged; writes are `SceneIntent`s. A write inside `EditorHistory.withoutRecording` is kept but is not an undo step (`"unrecorded"`). The source a glyph node shows (`updateNode({ sourceId })`) is session state, like the shown page: it writes nothing. `Scene` owns `ShiftNode` placement only. It must not import or retain `Glyph`, `GlyphLayer`, or resolved geometry. Navigation finishes `Font.loadGlyph()` before entering the editor route, and the route synchronously confirms acquisition before publishing the glyph as the child node of the active page's run (`TextRunNodeDefinition.editItem`).

**Architecture Invariant:** The scene's roots are pages (`PageNode`, behavior in `PageNodeDefinition`: no bounds, never hit, draws nothing), and every other node descends from exactly one. The canvas shows one page: `Scene.shownPageIdCell` is its one owner (session-only, never undone), so `Scene.cell`, `nodes`, `nodesOfKind`, `only`, and `first` answer for the shown page; they are computed once per scene change or page switch, never walked per frame. Lookups by id, `nodesReferencing`, `pageOf`, and `allNodes` see every page. A node created without a parent goes on the shown page. A document gets "Page 1" when it is created or upgraded (shift-store), and a session without a document starts with one. Siblings are ordered by `IndexKey`: keys shift-font makes (`index_key`, over the `fractional_index` crate, through `@shift/wasm`) in the crate's hex string form, which compares as plain strings, so a move writes one key and ordering needs no call. `editor.pages` (`Pages`) edits pages inside history captures, one undo step each, keeps each page's camera in `camerasCell` (a deleted page keeps its own, so undoing the delete shows it as it was left; the window saves them with its view state through `cameras` and `restoreCameras`), and `activate` switches the shown page through `Scene.showPage`. An undo or redo shows the page its edit changed before the change draws: the document calls `Pages.reveal` with the step's `EditLocation` as it replays it, and `Pages.onReveal` tells the window's `WindowTabs`, which reopens the tab for it if needed (`reopenTabFor`) and shows it through the window's navigation. `Scene.deleteSubtree` owns a page's delete cascade; a run's items live in its text run node, so they go with it. `Text` is the only code that builds a run node: `Text.placeRun` without an undo step, and `Text.addRun`, as agents add proof text, as one; a run placed empty, as the Text tool places one at `Camera.textInsertionPoint`, is provisional, and the text model removes it when editing leaves it empty.

**Architecture Invariant:** Node definition queries (`unitsTransform`, `bounds`, `hit`, `childPlacement`, `draw`) run during rendering and hit testing and never write. Writes happen only in hooks (`onDoubleClick`, `onContentChange`) and in definition methods documented as writes (`TextRunNodeDefinition.editItem`). The editor calls hooks inside a history capture, so their writes, made through the ordinary `Scene`/`Editing` APIs, are one undo step with the action that triggered them; the rule is a convention, not a capability. `onContentChange` runs as a capture finishes (via `EditorHistory.onCaptureFinishing`) for each node whose record changed or that `references` a changed record (found through `Scene.nodesReferencing`), whoever changed it; edits outside a capture or inside `withoutRecording` do not run it.

**Architecture Invariant:** Node definitions are typed, editor-scoped behavior plugins shared by every scene node of their kind. Glyph-specific presentation state stays on `GlyphNodeDefinition`, not the generic `Editor`: its `GlyphOutlines` holds the session's comparison-outline choices (`OutlineVisibility`) and derives the source and named-instance targets drawn around the scene's first glyph node from them, the active source, and the editing set, while the definition resolves and strokes those locations during the ordinary content pass. The variation panel only toggles it.

**Architecture Invariant:** `Editor.#store` is the generic `ShiftStore<ShiftEditorRecord>` for session records only: selection, editing focus and the text caret. The injected `Editor.#fontStore` owns canonical complete Glyph objects. Neither store contains the other store's domain objects. `EditorHistory` captures only whole-record before/after replacements of session records; the document's font and scene edits are workspace effects, replayed by the engine's one history, and glyph geometry and workspace snapshots never enter editor-record history.

**Architecture Invariant:** `EditorHistory` is the workspace-lifetime ordering authority for completed user actions. A `HistoryEntry` composes TypeScript `RecordChange` effects with ordered workspace markers; Rust remains the sole owner of document snapshots and document undo/redo. Replay restores workspace effects before editor records, waits for pending edits, validates stale session IDs, and uses `WorkspaceEditCoordinator.discardRedo()` only when a TypeScript-only action abandons a document redo branch.

**Architecture Invariant:** History boundaries are explicit actions, not store subscriptions or raw input events. Clicks, double-clicks, completed pointer drags, selection commands, and completed editor commands seal captures; pointer cancellation restores the capture's starting records and records nothing. Hover, camera, tool state, route hydration, and intermediate drag frames are never history entries.

**Architecture Invariant:** `Font.loadGlyph()` is the only asynchronous Glyph acquisition API. `Editor.glyphForId()` is the synchronous runtime and NodeDefinition lookup: it returns the canonical complete Glyph when available, returns `null` otherwise, and never starts I/O. Use `Font.recordForId()` when code must distinguish a nonexistent current-font ID from a Glyph that has not been acquired. `LatestRequest` permits only the latest asynchronous catalog request to publish; superseded or invalidated results never replace the requested route glyph.

**Architecture Invariant:** Pointer events carry only `screen` and `scene` coordinates (`Coordinates`). Node-local conversion is not global: rendering enters a node's space via `ctx.canvas.withTransform(editor.sceneTransform(node), ...)`, and hit-test paths derive node-local coordinates with `Editor.toLocal` after identifying the target node.

**Architecture Invariant:** `EditorInput` owns raw pointer position, modifiers, and primary-button state. `pointerDownCell` becomes true on accepted pointer-down and resets on release, cancellation, or an editor interaction reset. Gesture interpretation remains separate: a click is emitted on release only when the press never crossed the drag threshold.

**Architecture Invariant:** Text is placed by scene nodes, not by an editor-global draw offset. `TextRunNodeDefinition` renders layout in node space at `node.size / unitsPerEm`; `TextEditing` stores the active node and item-identity carets. The edited glyph is a child `GlyphNode` of its run, placed and sized from layout through `NodeDefinition.childPlacement`.

**Architecture Invariant: CRITICAL:** `Camera` owns the affine matrices as lazily computed cells. Anything that reads viewport-derived values inside a `computed` or `effect` will auto-track. Calling `setRect()`, changing zoom/pan, or changing UPM invalidates both matrices and triggers downstream redraws automatically. Never cache matrix results outside a signal.

**Architecture Invariant: CRITICAL:** Rendering is driven by named reactive effects owned by `Renderer`. Each effect reads explicit dependency signals before drawing. If editor state should trigger a redraw, add a named read to the correct render dependency boundary -- do not request redraw imperatively from tools or UI handlers.

**Architecture Invariant:** `FrameHandler` deduplicates `requestAnimationFrame` calls per canvas layer. Multiple signal changes within a single frame coalesce into one render. Canvas lifecycle changes, such as replacing a layer context after resize, are represented as renderer surface signals so redraw causes remain inspectable.

**Architecture Invariant:** `Editor.positionSelection(ids)` is the canonical boundary from generic selected object IDs to one active reference `GlyphLayer` plus normalized point/anchor targets for every selected source. It expands segment and contour IDs, rejects unsupported or mixed-layer input, and asks the window's engine, synchronously, for each additional source's counterparts (`Font.counterparts`, `EngineReads.counterparts`), which requires that source's layer to match the reference completely. It performs no workspace I/O and carries no scene-node placement; pointer deltas and tool surfaces own coordinate context.

**Architecture Invariant:** Lifecycle events (`EventEmitter`) are for one-shot imperative actions; `LifecycleEventMap` contains `destroying` and the one-shot `previewMutationAttempted` notice. Continuous state changes use signals. Do not mix the two patterns.

**Architecture Invariant:** `Editor.toolCell` is the public active-tool state surface. It derives `{ id, state }` from the active tool instance and its `stateCell`; consumers use `toolIf(id)` for the active tool typed by its identity and do not reach through `ToolManager` for the active tool. Entering or leaving a glyph route resets the active tool instance, selection, hover, and editing scope so transient interaction state cannot cross glyphs. Route changes do not reset `EditorHistory`; replay filters stale session identities while preserving the workspace timeline. Replay restores document records before records that declare `scope: "session"`, so any record type can take part by declaring its scope.

**Architecture Invariant:** `ToolManager` is authoritative for installed manifests. `Editor.toolRegistryCell` derives reactive toolbar metadata, including hidden and disabled flags, from that collection. Both flags suppress user tool shortcuts while preserving programmatic activation, and `registerTool()` returns the `ToolRegistration` that exclusively owns replacement and removal of the contributed ID.

**Architecture Invariant:** Camera and text-layout metrics resolve from the active design location through `Font.metricsAtLocation()`. Exact master locations use authored source values; intermediate locations evaluate the Rust-built source-metric interpolation model. Glyph navigation preserves one stable UPM scale and origin rather than fitting each outline independently; empty, narrow, wide, and extreme glyphs therefore retain comparable editing scale.

**Architecture Invariant:** A newly created source becomes the editor's active source only after its workspace echo makes that identity readable from `Font`. While creation is pending, the editor exposes the requested external location with no active source ID, so catalog and rendering consumers cannot observe a dangling source.

**Architecture Invariant:** External axis location and exact source selection are bidirectionally synchronized. `activeSourceIdCell` is the reference source, while `editingSourceIdsCell` is the session-only multi-selection and always contains that reference when one exists. Scrubbing to an exact mapped source activates it and collapses the editing set; intermediate locations clear both. Selecting a source moves external controls to the location recovered from Rust-compiled mapping bases. Unreachable internal coordinates do not leak into external controls.

**Architecture Invariant:** `Selection` is a dumb ordered set of branded object IDs. Mutations go through `select()`, `add()`, `remove()`, and `toggle()`; behavior and live bounds come from resolving those IDs through `Editor.object()`.

**Architecture Invariant:** `Editor.insertContent()` inserts each non-empty contour's points through one `GlyphLayer.addPoints(contourId, edits)` call. All contours share one workspace transaction and undo step; returned identities preserve contour and point order, and portable geometry receives the requested offset exactly once.

**Architecture Invariant:** Glyph-domain hit testing belongs to glyph geometry and editor glyph lookup helpers. Tool-specific controls, such as select bounding-box handles, are owned and hit-tested by the tool that renders them.

**Architecture Invariant:** `Handles` tries the accelerated marker layer first and falls back to CPU canvas drawing if WebGL is unavailable. The marker-layer path packs all handle instances into a `Float32Array` for a single draw call. Handle styling describes location, not session capability: exact sources retain ordinary styles in authored and preview sessions; locations between sources use the `interpolated` theme state, including named instances unless they coincide with a source. This state overrides hover and selection styling without hiding handles during scrubbing.

## Codemap

```
editor/
  Editor.ts              -- Facade, wires all subsystems
  MultiSourceEditing.ts  -- Maps the active source's targets onto every other editing source
  Scene.ts               -- The document's scene as the editor reads it: the page tree and active-page queries, written as engine intents
  sceneNodes.ts          -- SceneNodes: translates shift-engine's scene nodes to ShiftNodes and run records, keeping unchanged objects
  SessionScene.ts        -- The scene of a session without an engine, held in @shift/wasm
  lifecycle.ts           -- EventEmitter for destruction and preview mutation notices
  managers/
    Camera.ts             -- UPM<->screen affine matrices, zoom, pan
  rendering/
    Renderer.ts          -- Canvas layer orchestration and RAF scheduling
    Canvas.ts            -- 2D drawing API wrapping CanvasRenderingContext2D
    FrameHandler.ts      -- RAF deduplication per render target
    FpsMonitor.ts        -- Rolling-window FPS measurement
    Theme.ts             -- EditorRenderTheme geometry and active CSS palette reader
    constants.ts         -- SCREEN_HIT_RADIUS (8px)
    markers/             -- WebGL marker shaders and instance packing
    overlays/            -- Guides, SnapLines, ControlLines, Segments, Anchors,
                            DebugOverlays, handleDrawing, and Handles
                            (marker-layer handle rendering with CPU fallback)
```

## Key Types

- **`Editor`** -- Facade class. Owns `Selection`, `Hover`, `Camera`, `Renderer`, `ToolManager`, `Clipboard`, `EventEmitter`, and the workspace transaction facade. Its immutable `sessionMode` makes a preview's font refuse edits, which publish `previewMutationAttempted` for presentation code. The canvas lock is display-only. Passed directly to tools and NodeDefinitions; `glyphForId()` exposes already-acquired canonical Glyphs without exposing FontStore.
- **`Scene`** -- The editor's API over the document's scene (a `SceneDocument`): node-level queries (`nodesOfKind`, `only`, `first`), scoped to the active page, each text run's items (`run`, `runsCell`), and writes as scene intents (`createNode`, `updateNode`, `setRunItems`, `deleteSubtree`).
- **`Pages`** (`lib/pages/Pages.ts`) -- `editor.pages`: the ordered page list (`listCell`, `list`), the page shown (`activeCell`), `create`, `rename`, `move`, `delete` (never the last page; deletes the page's subtree), `activate`, and `pageOf`. Node kinds come from the open `SceneNodeKinds` registry. Glyph acquisition and retained object ownership remain outside Scene.
- **`ShiftStore<ShiftEditorRecord>`** -- Editor-owned generic record store for session state: selection, editing, and the text caret. Reactive readers subscribe narrowly: `record(id)` to one record, `recordsOfType(type)` to one record type, and `index(type, keys)` to one key of a reverse lookup that applies each change incrementally. Readers of `cell` rerun on every write.
- **`EditorHistory`** -- TypeScript action timeline over whole editor records plus ordered workspace markers. Captures finish synchronously; undo and redo await the workspace queue.
- **`HistoryCapture`** -- One explicit action boundary. `finish()` records its net effects; `cancel()` restores its starting records unless committed workspace effects must remain replayable.
- **`RecordChange`** -- Stable record identity with complete `before` and `after` values; `null` represents creation or deletion.
- **`FontStore`** -- Session-owned font state injected privately into Editor for synchronous lookup of already-loaded Glyph objects.
- **`Camera`** -- Owns zoom/pan signals, the computed view matrix (`Mat`), and all coordinate projection methods (`screenToScene`, `sceneToScreen`, `screenToSceneDistance`).
- **`Renderer`** -- Manages four stacked canvas layers (background, scene, markers/WebGL, overlay), their `FrameHandler` instances, and the canvas item layers that draw each pass.
- **`Canvas`** -- Thin wrapper around `CanvasRenderingContext2D` that tracks the current units-to-screen transform (`withSceneSpace()`/`withTransform()`/`withScreenSpace()`). Geometry is drawn in the current units; widths, dashes and radii are screen pixels applied in screen space, so nothing converts pixels to units. Carries `CameraTransform` and `EditorRenderTheme`.
- **`CameraTransform`** -- Value object: `{ view, zoom, logicalWidth, logicalHeight }`. Snapshot of viewport state passed to rendering code.
- **`Selection`** -- Ordered branded-ID selection state. It exposes `stateCell` and unwrapped ID getters; `Editor.selectionBoundsCell` resolves current live objects and their bounds.
- **`SelectableId`** -- Identity union imported from `@shift/types` and accepted by selection regardless of the object's concrete kind.
- **`Coordinates`** -- Pair of `{ screen, scene }` for a single pointer position. Node-local coordinates are derived after hit testing identifies the node being acted on.
- **`PositionSelection`** -- One active reference `GlyphLayer` and normalized point/anchor targets plus the corresponding targets on every completely matched editing layer. It contains edit ownership only, not scene placement or pointer coordinates.
- **`editingSourceIdsCell`** -- Session-only source selection for multi-source editing. The active source remains the reference; additional selected sources render as comparison outlines.
- **`MultiSourceEditing`** -- Owns cold topology matches keyed by target layer ID and resolves normalized reference targets across selected sources. Source, glyph, and `structureCell` changes invalidate matches; coordinate-only edits and preview frames preserve them. A latest-request boundary prevents superseded asynchronous results from publishing.
- **`Hover`** -- Tracks the currently hovered glyph-domain entity (point/anchor/segment). Tool-specific controls such as select bounding boxes stay with the owning tool.
- **`Handles`** -- Handle renderer that tries the accelerated marker layer and falls back to CPU drawing internally.
- **`FrameHandler`** -- Deduplicates `requestAnimationFrame` per render target. While a frame is pending, later requests are dropped without storing their callback -- the first callback wins.
- **`EventEmitter`** -- Typed emitter for destruction and preview mutation notices.
- **`EditorRenderTheme`** -- Shared visual config for editor-rendered elements. `readEditorRenderTheme` combines renderer-owned geometry with the active `--editor-*` CSS palette. The desktop theme registry maps the selected terminal-style palette into both UI and editor variables; tool-owned controls retain local geometry constants.
- **`SnapLines`** -- Stateless overlay renderer for semantic direction feedback. It translates glyph-local guide endpoints into scene space and draws the historical solid red line with crosses at its endpoints.

## How it works

### Construction and wiring

A session composition constructs `Editor` with the public `Font` model and its matching private `FontStore`. Editor creates its own `ShiftStore<ShiftEditorRecord>`, then wires managers and reactive effects. The rendering effects each read a specific set of signals and schedule the matching canvas layer for redraw. A cursor effect reads tool/hover state and updates the CSS cursor.

### Coordinate pipeline

```
Screen (logical canvas pixels, Y-down)
  -> Camera.screenToScene()  [inverse of view = Translate(pan)·Scale(zoom)]
Scene (Y-down, infinite, independent of canvas size)
  -> Editor.toLocal(node, …)  [inverse of sceneTransform(node)]
Node-local (the node's own units; glyphs are font units, Y-up)
```

Tools receive screen and scene coordinates from the pointer pipeline. Scene/node hit testing resolves any node-local coordinates needed by glyph editing tools.

`Camera` computes the scene-to-screen view as `Translate(pan)·Scale(zoom)`; it never depends on the canvas size. The inverse is lazily computed. Both are computed signals, so any dependent computed/effect auto-invalidates.

`Editor.sceneTransform(node)` is `frameToScene(node)·unitsTransform(node)`. Frames carry placement (each node's `position` in its parent's frame, or the position and size its parent's definition lays it out at via `childPlacement`); units are the node kind's own content transform (glyphs flip Y) and never apply to children. `Scene` builds a `Tree` snapshot (the generic one in `lib/utils/Tree.ts`) once per scene change: `Scene.nodes()` walks the active page's subtree parents first with siblings in the engine's order (by `index`, shift-font's `index_key`), so drawing paints children over their parent and hit testing (in reverse) tries children first; `children` and `parent` are lookups into it.

### Four canvas layers

| Layer      | Technology   | Content                                                     | Redraw trigger                    |
| ---------- | ------------ | ----------------------------------------------------------- | --------------------------------- |
| background | Canvas 2D    | Guides, tool backgrounds                                    | `#backgroundEffect`               |
| scene      | Canvas 2D    | Glyph outline, segments, handles (CPU), anchors, tool scene | `#sceneEffect`                    |
| handles    | WebGL (regl) | GPU-rendered point handles                                  | `#sceneEffect` (via scene render) |
| overlay    | Canvas 2D    | Bounding box outline, tool overlays                         | `#overlayEffect`                  |

Background, scene, and overlays start in scene space (`Canvas.withSceneSpace()` applies the view); each node draws inside `withTransform(sceneTransform(node))`, and the marker layer receives the same node-to-screen matrix as one uniform. Pixel-sized chrome (handles, anchors, crosses, icons) draws inside `withScreenSpace((screen, project) => …)`: `project` maps positions and angles from the outer units, and screen-only helpers require the `ScreenCanvas` it hands out, so they cannot be called from node units.

### Rendering pipeline

`Renderer.#renderScene()` draws `SceneLayer`, which runs three passes over the scene nodes:

1. Content pass -- `GlyphNodeDefinition` draws distinct translucent fills for closed root and component contours, stroked outlines, a themed blue outline over the full directly hovered component subtree, and optional debug overlays while editing. Display rendering fills closed contours and strokes open contours; it never implicitly fills an open gap. Registered source and named-instance references are then stroked directly as outline-only locations for that glyph node.
2. Delegates to `ToolManager.drawScene()` inside each glyph node's transform.
3. Controls pass -- draws hovered/selected segments, then control lines with frustum culling via `Canvas.visibleBounds()`, then handles (GPU marker rendering with CPU fallback), then anchors.

### Zoom-to-cursor

`Camera.zoomToPoint()` records UPM at cursor before zoom, applies new zoom, re-projects, and adjusts pan to compensate for drift. Because matrices are computed signals, the second projection automatically uses the updated zoom.

### Position selection boundary

`Editor.positionSelection(ids)` resolves points and anchors directly, expands selected segments and contours to points, and verifies that every reference target belongs to the active authored layer. For each additional editing source it asks the engine for those identities' counterparts in that source's layer; an incomplete match makes the selection unavailable rather than producing a partial edit. Select-tool behaviors freeze the result with `PositionEdits.fromSelection(...)`; preview frames then perform local numeric mutations only, while scene-space gesture calculations remain in the tool layer.

### Source editing selection

A plain source-row click activates that source and collapses the editing set. Shift-click replaces the set with the authored-order range from the active reference to the clicked source; Cmd/Ctrl-click toggles a non-reference source. Cmd/Ctrl+E selects every source without changing the reference. Escape reaches source selection only after the active tool declines it, so gestures and geometry selection cancel first; it then collapses the set to the reference. `GlyphOutlines` outlines non-reference selected sources automatically; hiding one from its row lasts until it leaves the editing set. Source eye controls independently add preview-only outlines, so a source can remain outside the editing set while still being visible for comparison.

`MultiSourceEditing` keeps no matches: each resolve reads the counterparts from the window's engine (shift-font's `GlyphLayer::match_with`), unsaved edits included, loading the glyph into the engine first if it has not been, so a structure change in any source is seen by the next interaction with nothing to invalidate. Move, nudge, scale, and rotate freeze the resolved targets, preview every layer without IPC, and finish all layer edits inside one workspace transaction and undo entry. Scale and rotate preserve reference-driven feedback while mapping the selection pivot proportionally into each target layer's bounds.

### Unified action history

`ShiftStore.onChange()` publishes each whole-record replacement. An open history capture journals the first `before` and latest `after` values for only those touched IDs, then uses semantic value equality to drop net-zero writes when it finishes; capture cost therefore scales with changed records rather than every scene record. One-shot actions use `EditorHistory.capture()` or `captureAsync()`, which finish successful work and cancel failed work before rethrowing. Direct `begin()` handles only actions whose lifetime spans separate events, such as pointer drag start through end or cancellation. Replay batches non-session records first and selection/editing records second, after any workspace undo or redo has restored document geometry.

`WorkspaceEditCoordinator.onEdit()` publishes renderer-local `accepted`, `committed`, and `failed` events keyed by `PendingEditId`. Accepted edits attach to the open capture or create a workspace-only entry. Undo and redo wait for every pending operation. A failed apply is removed after workspace resynchronization; later changes to the same editor record have their first `before` value rebased, so failure rollback cannot overwrite a newer user action or shift the Rust undo stack.

A new editor-only entry clears editor redo immediately. If the abandoned redo branch contains workspace effects, history serializes `discardRedo()` behind pending applies. Entries may contain multiple accepted workspace operations, but ordinary transaction boundaries should group related intents into one document operation.

### Editing result selection

Paste selects inserted objects and activates Select before awaiting the workspace echo. Boolean operations await their committed geometry and select every newly created result contour, including an empty selection when the result has no contours. Paste, Boolean, Cut, Delete, Duplicate, Select All, and Deselect own explicit capture boundaries so their document and record effects replay as one action.

### Deletion

`Editor.deleteSelection(mode)` normalizes point, segment, and contour selection against the active authored layer and delegates to `GlyphLayer.deletePoints`. Delete and Backspace use `"fit"`; Shift selects `"gap"`. Native-menu Delete uses the same default reconnection behavior. Reconnection never raises the original span's highest degree: lines stay lines, quadratic/line mixtures stay quadratic, and spans containing cubics are fitted as cubics. Selecting a segment is equivalent to selecting all of its points. Component-only selections remove the matched components in every selected source; anchor-only selections remove the matched anchors in every selected source. Unsupported, missing, or mixed point-and-anchor selections refuse without mutation.

`Editor.decomposeSelection()` accepts the same component-only selections, replaces the matched components in every selected source with their base outlines as one undo step, and clears selection. Successful deletion clears selection and hover and awaits the workspace echo; geometry removal and selection clearing are one unified undo step.

### Hit testing

Glyph geometry exposes domain hit queries for points, anchors, and segments. Tool-specific surfaces compose those queries with their own controls; for example, the select tool owns bounding-box hit testing and rendering through `SelectBoundingBox`.

## Workflow recipes

### Add a new signal that triggers scene redraw

1. Declare a `WritableSignal<T>` field on `Editor`.
2. Initialize it in the constructor.
3. Read the signal in the scene render pass so `#sceneEffect` tracks it (just reference `.value`).
4. The `FrameHandler` coalesces the redraw automatically.

### Add a new rendering indicator

1. Create a class under `rendering/overlays/` with a `draw(canvas: Canvas, ...)` method.
2. Instantiate it as a private field on `GlyphNodeDefinition` alongside the existing drawers (e.g. `#myIndicator = new MyIndicator()`), or on the owning tool if it is tool-specific.
3. Call `#myIndicator.draw(canvas, ...)` from the appropriate canvas item layer or tool draw hook.
4. If it depends on new state, read that state in the appropriate effect. Position interactions should publish semantic `PositionGuide` values and delegate their visual treatment to `SnapLines` rather than drawing snap geometry directly.

### Add a new selectable entity kind

1. Define or import its branded identity and guard.
2. Add the identity to `ShiftId` and `SelectableId` in `@shift/types`.
3. Resolve it in `Editor.object()` and provide live object bounds.
4. Add editor tests for lookup, selection bounds, and invalidation after edits.

### Add a scene node kind

1. Declare the node type, extending `Node`, and register it on the open `SceneNodeKinds` interface. A package outside the editor augments `@shift/editor/types` with `declare module "@shift/editor/types" { interface SceneNodeKinds { "acme.guide": GuideNode } }`; `ShiftNode`, `NodeKind`, `NodeOfKind` and `scene.nodesOfKind`/`only`/`first` then type the new kind.
2. Implement its `NodeDefinition` and register it on `NodeDefinitionByKind`.
3. Offer capabilities through the definition (for example `textItems` for nodes that lay out text), so editor commands reach the new kind without switching on built-in kinds.
4. Pick nodes by name: `scene.only(kind)` for the one node of a kind (null with none or several) and `scene.first(kind)` for the first in scene order. `shift/prefer-scene-only` rejects indexing `nodesOfKind(kind)` by hand.

## Gotchas

- **Forgetting to read a signal in an effect** -- The canvas will not redraw when that state changes. Each effect must explicitly read `.value` of every signal it depends on.
- **Caching `CameraTransform` across frames** -- `getCameraTransform()` returns a snapshot object. It is correct for one frame but stale after zoom/pan changes. Rendering code gets a fresh one via `Renderer.#getCanvas()`.
- **Position edit lifecycle** -- Every fluent position edit must be committed or discarded. Terminal calls are idempotent, but forgetting both leaves an active `GlyphLayerEdit` on the layer.
- **Hover mutual exclusion** -- `Hover` stores one glyph-domain target at a time. Tool-specific hover state should stay with the owning tool.
- **Marker fallback** -- `Handles.draw()` tries the accelerated marker layer first. If WebGL is unavailable, it falls back to CPU canvas drawing internally.
- **Node-local coordinates** -- Derived after hit testing identifies the scene node being acted on. Do not add editor-global glyph-local coordinates back to tool events.

## Verification

- `pnpm test:desktop src/renderer/src/lib/editor/` -- real-editor tests for managers, hit testing, sidebearings, lifecycle, plus editor-outcome suites for boolean operations, clipboard copy/paste, glyph metrics, and unified editor history. `EditorHistory.test.ts` covers selection-only actions, changed-record journaling, compound geometry/selection actions, marquee coalescing and cancellation, redo branching, and failed-apply rebasing through the real workspace.
- `pnpm --filter @shift/editor test src/lib/nodes` -- outline choices (row, show-all, editing set) in `OutlineVisibility`; `pnpm test:desktop src/renderer/src/behaviour/variation` -- which outlines the glyph draws from them.
- Outcome tests treat editor actions as asynchronous: metric setters need `await editor.settle()` before asserting, clipboard and history actions (`copy`, `paste`, `undo`, `redo`) return promises that must be awaited, and drag helpers give every drag sample its cumulative delta from the pointer-down origin.
- [Deletion topology](../../../../../../apps/desktop/src/renderer/src/behaviour/editing/delete-points.test.ts), [fitting and degree preservation](../../../../../../apps/desktop/src/renderer/src/behaviour/editing/delete-and-fit.test.ts), [handle deletion](../../../../../../apps/desktop/src/renderer/src/behaviour/editing/delete-handles.test.ts), and [save-and-reopen tests](../../../../../../apps/desktop/src/renderer/src/behaviour/document/save-and-reopen.test.ts) cover fitted/gap deletion, exact undo/redo, and saved geometry. Run them and the real-canvas Electron suite with:

  ```bash
  pnpm test:desktop src/renderer/src/behaviour/editing src/renderer/src/behaviour/document/save-and-reopen.test.ts
  pnpm test:e2e:visual e2e/deletion.spec.ts
  ```

- `pnpm test:desktop src/renderer/src/lib/model/positions/PositionEdits.test.ts` -- position-edit (move/rotate/scale) tests.
- `pnpm test:desktop src/renderer/src/lib/editor/managers/Camera.test.ts` -- camera manager tests.
- `pnpm test:e2e:visual e2e/glyph-navigation.spec.ts e2e/glyph-view.spec.ts e2e/tools.spec.ts` -- stale/transient navigation, stable UPM framing, and DOM cancellation evidence.
- Manual: open a preview font, verify Pen and Shape are disabled, drag a selection marquee without selecting points, click geometry or the sidebar lock, and verify the notice offers conversion only for convertible sources. The canvas lock must not open a notice.

## Related

- `Font` -- Font metadata, source and metric APIs, mutation boundaries, and asynchronous Glyph acquisition.
- `WorkspaceEditCoordinator` -- undo/redo boundary for layer mutations and explicit editor transactions.
- `ToolManager` -- Tool lifecycle and dispatch; `Editor.#toolManager`. Tools receive `Editor` to access all subsystems.
- `Clipboard` -- Copy/cut/paste via `Editor.#clipboard`. `read({ unitsPerEm })` reads the system clipboard's text: Shift's own payload, or text an importer reads (`SvgImporter` recognises SVG-looking text and bare path data; shift-font reads documents and fragments through `@shift/wasm`, fitting them to the font's em), or why neither (`unsupported` with a reason: `invalid-svg`, `unsupported`, or `html-only`). Only when the text cannot decide the outcome (it is blank) does it list the offered formats (`SystemClipboard.availableFormats`, optional: a host without it pastes text as before and cannot tell HTML alone from an empty clipboard); `html-only` is HTML offered with no plain text, as Figma's plain copy does. A failure to list formats never discards text that was read, and an importer's failure is never the stale last copy; only an unreadable system clipboard text falls back to that. Each reason, `partial` for a paste that skipped `use`, `text`, `image` or `foreignObject` content, and `no-destination` for content read when no drawing the user can see could take it (the overview's grid, whose selected glyph is drawn on a page that is not on screen; no glyph or several on the canvas; a location between masters) is published as a new `PasteNotice` on `Editor.pasteNoticeCell`, which the font window's `PasteToasts` shows once on every screen. `Editor.paste(drawingShown)` runs one at a time, from read through insertion, so overlapping pastes never share an offset. It takes its destination, the one drawn layer, when it is invoked, and only while `drawingShown()` says the drawing is on screen (the desktop answers from its route: false on the overview, `WindowNavigation.drawingShown`; the menu route and Cmd+V both pass it, the keyboard router's `KeyContext.drawingShown`, and it is asked again when the content is read, so a paste still waiting on the clipboard when the overview comes back inserts nothing); if the destination differs by the time the content is read, nothing is inserted, no notice is shown and the paste is not counted. Keyboard paste on the canvas always has a drawing. A paste's offset comes with the read result and counts only once `confirmPaste` is called after the insert: Shift content steps 20 units from the first paste, external content lands where its own placement says and steps 20 per repeat of the same text. Offsets start over whenever the clipboard holds something other than the last time it was read or written, even if that was something that could not be pasted.
- `Font` -- Font model access; `Editor.font` for metrics, glyph names, composites.
- `Selection` -- `Editor.selection` (public). Point/anchor/segment selection with computed contour queries.
- `Mat` (from `@shift/geo`) -- 2D affine matrix used by `Camera` for coordinate transforms.
- `Segment` (from `@shift/glyph-state`) -- Segment iteration and hit testing backing glyph geometry's `hitAt()` (`lib/model/Glyph.ts`), surfaced to the pointer pipeline through `GlyphNodeDefinition.hit()`.
- `MarkerLayer` (from `graphics/backends`) -- WebGL context for GPU marker rendering.

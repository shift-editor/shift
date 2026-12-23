import { batch } from "../signals";
import type { Point2D } from "@shift/geo";
import type { CornerScope } from "@shift/wasm/protocol";
import type { NewPoint } from "@shift/glyph-state";
import {
  mintAnchorId,
  mintContourId,
  mintPointId,
  type AnchorId,
  type AnchorSeed,
  type ContourId,
  type LayerCornerIds,
  type PointId,
  type PointSeed,
} from "@shift/types";
import type { GlyphLayer, GlyphLayerPosition, GlyphLayerPositions } from "./Glyph";
import type { CompanionLayer } from "../../types/glyphLayerEdit";
import type { GlyphLayerState } from "./GlyphLayerState";

/** The corner radius a gesture last asked for. */
interface CornerRadiusRequest {
  readonly pointId: PointId;
  readonly radius: number;
  readonly ids: readonly LayerCornerIds[];
  /** Which drawings the request changes, fixed when the gesture began. */
  readonly scope: CornerScope;
}

/**
 * One reversible edit to a glyph layer, previewed as it is made.
 *
 * Structural steps (contours, points, anchors, smoothness, closing) are shown
 * as the window's engine applies them to the base, without keeping them;
 * moved positions are patched on top. Finishing restores the base and commits
 * the final steps through the workspace intent path in one reactive batch;
 * canceling restores that base.
 *
 * An edit whose steps reach other layers of the glyph (a corner radius over
 * every drawing, which the engine applies to all of them or none) opens them as
 * companions: their bases are held, previewed, restored, and finished with the
 * first layer's. An edit that reaches only its own layer opens none.
 */
export class GlyphLayerEdit {
  readonly #glyphLayer: GlyphLayer;
  readonly #state: GlyphLayerState;
  readonly #companions: readonly CompanionLayer[];

  readonly #contours = new Map<ContourId, boolean>();
  readonly #points = new Map<ContourId, PointSeed[]>();
  readonly #anchors = new Map<AnchorId, AnchorSeed>();
  readonly #smoothPoints = new Map<PointId, boolean>();
  readonly #positions = new Map<string, GlyphLayerPosition>();
  readonly #closedContours = new Set<ContourId>();
  #cornerRadius: CornerRadiusRequest | null = null;
  #closed = false;

  /**
   * @param companions - Layers the edit's steps also change, each of which must have no active edit.
   * @throws {Error} When a layer already has an active edit; no layer is then left in one.
   */
  constructor(
    glyphLayer: GlyphLayer,
    state: GlyphLayerState,
    companions: readonly CompanionLayer[] = [],
  ) {
    this.#glyphLayer = glyphLayer;
    this.#state = state;
    this.#companions = companions;

    const opened: GlyphLayerState[] = [];
    try {
      for (const held of [state, ...companions.map((companion) => companion.state)]) {
        held.beginEdit(() => this.#reapply());
        opened.push(held);
      }
    } catch (error) {
      for (const held of opened) held.cancelEdit();
      throw error;
    }
  }

  addContour(closed: boolean): ContourId {
    return this.#step(() => {
      const contourId = mintContourId();
      this.#contours.set(contourId, closed);
      return contourId;
    });
  }

  addPoints(contourId: ContourId, points: readonly NewPoint[]): readonly PointId[] {
    if (points.length === 0) {
      this.#assertOpen();
      return [];
    }
    return this.#step(() => {
      const seeds = points.map((point) => ({ id: mintPointId(), ...point }));
      const previous = this.#points.get(contourId) ?? [];
      this.#points.set(contourId, [...previous, ...seeds]);
      return seeds.map((point) => point.id);
    });
  }

  addAnchor(name: string | null, position: Point2D): AnchorId {
    return this.#step(() => {
      const anchor: AnchorSeed = {
        id: mintAnchorId(),
        x: position.x,
        y: position.y,
        name: name === null ? undefined : name,
      };
      this.#anchors.set(anchor.id, anchor);
      return anchor.id;
    });
  }

  setPointSmooth(pointId: PointId, smooth: boolean): void {
    this.#step(() => this.#smoothPoints.set(pointId, smooth));
  }

  /**
   * Requests that the corner at `pointId` have `radius`, in place of any earlier request:
   * the gesture replays one request against its base each frame, and commits the last.
   *
   * @remarks
   * The engine rounds the corner in the drawings `scope` names: this edit's layer alone, or every
   * drawing of the glyph or none, whose other layers the edit then holds as companions. When it
   * refuses the request, the earlier request stays and the layers show it, as the gesture's last
   * accepted frame.
   *
   * @param pointId - The corner's point, or either end of its fillet.
   * @param radius - The fillet radius in font units; zero restores the sharp corner.
   * @param ids - The identities a sharp corner's new points take in each drawing the scope reaches,
   *   minted once per gesture.
   * @param scope - Which drawings change, fixed for the gesture. For every drawing it carries what
   *   the gesture checked when it began: while no other change has reached the drawings, the engine
   *   reads those rather than matching and aligning them again each frame; the commit always
   *   checks them again, and never narrows to this layer.
   * @returns Whether the engine accepted the request.
   */
  setCornerRadius(
    pointId: PointId,
    radius: number,
    ids: readonly LayerCornerIds[],
    scope: CornerScope,
  ): boolean {
    this.#assertOpen();
    const earlier = this.#cornerRadius;
    this.#cornerRadius = { pointId, radius, ids, scope };
    try {
      this.#preview();
      return true;
    } catch {
      this.#cornerRadius = earlier;
      this.#preview();
      return false;
    }
  }

  /** Whether the edit can still take steps: it is not finished, canceled, or ended by another change. */
  get isOpen(): boolean {
    return !this.#closed;
  }

  closeContour(contourId: ContourId): void {
    this.#step(() => this.#closedContours.add(contourId));
  }

  setPositions(positions: GlyphLayerPositions): void {
    this.#assertOpen();
    if (positions.length === 0) return;

    if (this.#state.positionsFor(positions).length !== positions.length) {
      throw new Error("cannot set positions outside the active glyph layer edit");
    }

    for (const position of positions) {
      this.#positions.set(`${position.kind}:${position.id}`, position);
    }
    this.#state.patchPositions(positions);
    // The layer draws the moved positions itself; text lays out from them
    // in the window's engine.
    this.#glyphLayer.previewInText(() => {
      this.#structuralSteps(true);
      this.#glyphLayer.applyPositionPatch([...this.#positions.values()]);
    });
  }

  finish(label: string): void {
    if (this.#closed) return;
    this.#closed = true;

    this.#glyphLayer.transaction(label, () => {
      batch(() => {
        // Every base is back before the steps run, so the commit starts from the layers as they began.
        for (const { state } of this.#companions) state.finishEdit(() => {});
        this.#state.finishEdit(() => {
          this.#structuralSteps(false);
          const positions = [...this.#positions.values()];
          if (positions.length > 0) this.#glyphLayer.applyPositionPatch(positions);
        });
      });
    });
  }

  cancel(): void {
    if (this.#closed) return;
    this.#closed = true;
    batch(() => {
      for (const { state } of this.#companions) state.cancelEdit();
      this.#state.cancelEdit();
    });
  }

  /**
   * Answers another change reaching one of the edit's layers.
   *
   * @remarks
   * A corner radius is planned once, from the drawings as the gesture began, and every frame
   * replays that plan, so a base that has changed would have it plan radii from the changed
   * drawings. The gesture ends instead: every layer shows its base again, the changed one as the
   * change left it, and {@link GlyphLayerEdit.isOpen} turns false. Other edits show themselves
   * again on the new base.
   */
  #reapply(): void {
    if (this.#cornerRadius) {
      this.cancel();
      return;
    }

    this.#preview();
  }

  /** Records one structural step of the open edit with `record`, then previews the gesture with it. */
  #step<T>(record: () => T): T {
    this.#assertOpen();
    const result = record();
    this.#preview();
    return result;
  }

  /**
   * Shows the gesture so far: its structural steps as the window's engine
   * applies them to the base, then the positions it has moved on top.
   */
  #preview(): void {
    const others = this.#companions.map((companion) => companion.layer);
    batch(() => {
      this.#glyphLayer.previewAcross(() => this.#structuralSteps(true), others);
      this.#state.patchPositions([...this.#positions.values()]);
    });
  }

  /**
   * The gesture's contours, points, anchors, smoothness and closings, as the commit sends them.
   *
   * @param checked - Whether a corner radius over every drawing carries the drawings the gesture
   *   checked when it began; the commit has shift-font check them again.
   */
  #structuralSteps(checked: boolean): void {
    for (const [contourId, closed] of this.#contours) {
      this.#glyphLayer.addContourSeed(contourId, closed);
    }
    for (const [contourId, points] of this.#points) {
      this.#glyphLayer.addPointSeeds(contourId, points);
    }
    this.#glyphLayer.addAnchorSeeds([...this.#anchors.values()]);
    for (const [pointId, smooth] of this.#smoothPoints) {
      this.#glyphLayer.setPointSmooth(pointId, smooth);
    }
    for (const contourId of this.#closedContours) {
      this.#glyphLayer.closeContour(contourId);
    }
    if (this.#cornerRadius) {
      const { pointId, radius, ids, scope } = this.#cornerRadius;
      this.#glyphLayer.setCornerRadius(
        pointId,
        radius,
        ids,
        checked ? scope : recheckedScope(scope),
      );
    }
  }

  #assertOpen(): void {
    if (this.#closed) throw new Error("glyph layer edit is closed");
  }
}

/** `scope` for a commit: every drawing is checked again as the font has them, and one layer stays one layer. */
function recheckedScope(scope: CornerScope): CornerScope {
  switch (scope.kind) {
    case "editedLayer":
      return scope;
    case "everyDrawing":
      return { kind: "everyDrawing", verified: [] };
  }
}

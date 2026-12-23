import { mintPointId, type LayerCornerIds, type PointId } from "@shift/types";
import type { Point2D } from "@shift/geo";
import type { CornerGeometry, CornerScope } from "@shift/wasm/protocol";
import type { ToolContext } from "../../core/Behavior";
import type {
  ClickEvent,
  DoubleClickEvent,
  DragEvent,
  DragStartEvent,
} from "../../core/GestureDetector";
import type { GlyphLayerEdit } from "../../../model/GlyphLayerEdit";
import type { CornerWidgetTarget } from "../../../../types/cornerWidget";
import { acceptedRadius, requestedRadius, type CornerWidgetProps } from "../CornerWidget";
import type { Select } from "../Select";
import type { SelectBehavior, SelectState } from "../types";
import type { GlyphNode } from "../../../../types/node";

/** Radii closer than this are the same radius, once read back through shift-font. */
const SAME_RADIUS = 1e-9;

/** A radius gesture in flight: its edit, and the corner as the gesture began. */
interface RadiusSession {
  readonly edit: GlyphLayerEdit;
  readonly node: GlyphNode;
  readonly pointId: PointId;
  /** The drawings the gesture rounds, each with the corner's point in it; the edited layer first. */
  readonly targets: readonly CornerWidgetTarget[];
  /** The points rounding adds in each of the targets, minted once for the whole gesture. */
  readonly ids: readonly LayerCornerIds[];
  /** Which drawings shift-font changes, fixed when the pointer went down. */
  readonly scope: CornerScope;
  readonly corner: CornerGeometry;
  readonly pressed: Point2D;
  /** Each target's radius as the gesture began. */
  readonly originals: readonly (number | null)[];
}

/**
 * Drags the dot inside a selected corner to round it, or back to sharp at zero.
 *
 * @remarks
 * Runs before Selection, Resize, Rotate, BendCurve and Translate, so a press on
 * the dot never starts one of them. The radius follows the pointer's motion
 * along the corner's bisector from where it went down, so the dot does not jump.
 * Each frame replaces one request on a {@link GlyphLayerEdit}, which shift-font
 * applies to the edited layer alone, like any other point edit. With Alt held when the pointer
 * went down it applies to every drawing of the glyph or none, when they all match, line up and
 * agree on the corner, and to the edited layer alone when they do not. That scope is fixed at
 * pointer-down: pressing or releasing Alt mid-drag changes nothing. A refused frame leaves the
 * last accepted one showing. Finishing is one undo entry, a gesture that ends with every
 * layer it edits at its starting radius leaves none, and a cancel restores every base.
 */
export class CornerRadiusDrag implements SelectBehavior {
  #session: RadiusSession | null = null;
  #done: (() => void) | null = null;

  /**
   * A press on the dot that never became a drag is not a click on the canvas: it keeps the selection the dot belongs to.
   *
   * @remarks
   * Shift is left to Selection. The widget hides while its hit area overlaps a point or handle, so
   * nothing the dot covers is a point that Shift-click would need to reach.
   */
  onClick(state: SelectState, ctx: ToolContext<SelectState, Select>, event: ClickEvent): boolean {
    if (state.type !== "ready") return false;
    if (event.shiftKey) return false;

    return ctx.tool.cornerWidget.hit(event.coords) !== null;
  }

  /** The dot owns its double-clicks, so none reaches ToggleSmooth, SegmentDoubleClick or a node's handler through it. */
  onDoubleClick(
    state: SelectState,
    ctx: ToolContext<SelectState, Select>,
    event: DoubleClickEvent,
  ): boolean {
    if (state.type !== "ready") return false;

    return ctx.tool.cornerWidget.hit(event.coords) !== null;
  }

  onDragStart(
    state: SelectState,
    ctx: ToolContext<SelectState, Select>,
    event: DragStartEvent,
  ): boolean {
    if (state.type !== "ready") return false;

    const widget = ctx.tool.cornerWidget.hit(event.origin);
    if (!widget) return false;

    this.#begin(ctx, widget, event);
    return true;
  }

  onDrag(state: SelectState, ctx: ToolContext<SelectState, Select>, event: DragEvent): boolean {
    if (state.type !== "rounding") return false;

    const session = this.#session;
    if (!session) return false;

    // Another change reached a drawing mid-gesture, which ended the edit.
    if (!session.edit.isOpen) {
      this.#abandon(ctx);
      return true;
    }

    const pointer = ctx.editor.toLocal(session.node, event.coords.scene);
    const requested = requestedRadius(session.corner, session.pressed, pointer);
    const accepted = session.edit.setCornerRadius(
      session.pointId,
      requested,
      session.ids,
      session.scope,
    );
    if (!accepted) return true;

    // shift-font keeps every radius it accepts recognisable as a fillet (its
    // corner tests pin that), and nothing but this gesture edits the layer while
    // it runs, so a null read-back is unreachable through editor input. Cancelling
    // is the safe answer if it ever happens.
    if (!this.#readsAsCorner(session)) this.#abandon(ctx);

    return true;
  }

  onDragEnd(state: SelectState, ctx: ToolContext<SelectState, Select>): boolean {
    if (state.type !== "rounding") return false;

    const session = this.#session;
    if (session) this.#settle(session);

    if (this.#done) this.#done();
    this.#cleanup();
    ctx.setState({ type: "ready" });
    return true;
  }

  onDragCancel(state: SelectState, ctx: ToolContext<SelectState, Select>): boolean {
    if (state.type !== "rounding") return false;

    this.#session?.edit.cancel();
    if (this.#done) this.#done();
    this.#cleanup();
    ctx.setState({ type: "ready" });
    return true;
  }

  #begin(
    ctx: ToolContext<SelectState, Select>,
    widget: CornerWidgetProps,
    event: DragStartEvent,
  ): void {
    const targets = event.altKey ? this.#everyDrawing(ctx, widget) : null;
    const edited: CornerWidgetTarget = {
      layer: widget.layer,
      pointId: widget.pointId,
      contourId: widget.contourId,
    };
    const rounded = targets ?? [edited];
    const edit = widget.layer.beginEdit(rounded.slice(1).map((target) => target.layer));
    this.#done = ctx.onCancel(() => edit.cancel());
    this.#session = {
      edit,
      node: widget.node,
      pointId: widget.pointId,
      targets: rounded,
      ids: rounded.map((target) => ({
        layerId: target.layer.id,
        ids: { controlIn: mintPointId(), controlOut: mintPointId(), end: mintPointId() },
      })),
      scope: targets
        ? {
            kind: "everyDrawing",
            verified: targets.map((target) => ({
              layerId: target.layer.id,
              pointId: target.pointId,
            })),
          }
        : { kind: "editedLayer" },
      corner: widget.corner,
      pressed: ctx.editor.toLocal(widget.node, event.origin.scene),
      originals: rounded.map(acceptedRadius),
    };
    ctx.setState({ type: "rounding", offset: widget.offset });
  }

  /**
   * The glyph's drawings the corner rounds in together, the edited layer's first, or null when
   * shift-font refuses the corner in one of them.
   *
   * @remarks
   * A method of the gesture, not a computed, so it loads the glyph into the engine itself. Only
   * that refusal falls back to the edited layer: a glyph, drawing or contour the editor lacks
   * after shift-font accepted is a broken invariant and throws, before the gesture sets up anything.
   */
  #everyDrawing(
    ctx: ToolContext<SelectState, Select>,
    widget: CornerWidgetProps,
  ): readonly CornerWidgetTarget[] | null {
    const { editor } = ctx;
    const glyphId = editor.font.glyphIdForLayer(widget.layer.id);
    if (!glyphId) throw new Error(`Layer ${widget.layer.id} belongs to no glyph`);

    const glyph = editor.glyphForId(glyphId);
    if (!glyph) throw new Error(`Glyph ${glyphId} of layer ${widget.layer.id} is not loaded`);

    editor.font.preloadLaidOut([glyphId]);
    const read = editor.font.cornerTargets(widget.layer.id, widget.pointId);
    if (!read) return null;

    const targets: CornerWidgetTarget[] = [];
    for (const target of read) {
      const drawing = glyph.layerForId(target.layerId);
      if (!drawing) throw new Error(`Glyph ${glyphId} has no layer ${target.layerId}`);

      const contourId = drawing.contourIdOfPoint(target.pointId);
      if (!contourId) {
        throw new Error(`Layer ${target.layerId} has no contour for point ${target.pointId}`);
      }

      targets.push({ layer: drawing, pointId: target.pointId, contourId });
    }
    return targets;
  }

  /** Whether the previewed layer's corner still reads back as a fillet shift-font recognises. */
  #readsAsCorner(session: RadiusSession): boolean {
    const [active] = session.targets;
    return !!active && acceptedRadius(active) !== null;
  }

  /** Drops the gesture and its preview, for a corner shift-font no longer recognises or a drawing another change reached. */
  #abandon(ctx: ToolContext<SelectState, Select>): void {
    this.#session?.edit.cancel();
    if (this.#done) this.#done();
    this.#cleanup();
    ctx.setState({ type: "ready" });
  }

  /** Whether every layer the gesture rounds ended at the radius it began with. */
  #unchanged(session: RadiusSession): boolean {
    return session.targets.every((target, index) => {
      const original = session.originals[index] ?? null;
      const final = acceptedRadius(target);
      if (original === null || final === null) return false;

      return Math.abs(final - original) < SAME_RADIUS;
    });
  }

  /** Commits the gesture, unless it ended where it began in every layer it rounds. */
  #settle(session: RadiusSession): void {
    if (this.#unchanged(session)) {
      session.edit.cancel();
      return;
    }

    session.edit.finish("Round corner");
  }

  #cleanup(): void {
    this.#session = null;
    this.#done = null;
  }
}

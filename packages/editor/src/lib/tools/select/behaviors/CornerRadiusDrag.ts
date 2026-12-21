import { mintPointId, type LayerCornerIds, type PointId } from "@shift/types";
import type { Point2D } from "@shift/geo";
import type { CornerGeometry, CornerTarget } from "@shift/wasm/protocol";
import type { ToolContext } from "../../core/Behavior";
import type {
  ClickEvent,
  DoubleClickEvent,
  DragEvent,
  DragStartEvent,
} from "../../core/GestureDetector";
import type { GlyphLayerEdit } from "../../../model/GlyphLayerEdit";
import { acceptedRadius, requestedRadius, type CornerWidgetProps } from "../CornerWidget";
import type { Select } from "../Select";
import type { SelectBehavior, SelectState } from "../types";
import type { GlyphNode } from "../../../../types/node";

/** Radii closer than this are the same radius, once read back through shift-font. */
const SAME_RADIUS = 1e-9;

/** A radius gesture in flight: its edit, and the corner as the gesture began. */
interface RadiusSession {
  readonly edit: GlyphLayerEdit;
  readonly widget: CornerWidgetProps;
  readonly node: GlyphNode;
  readonly pointId: PointId;
  /** The points rounding adds in each drawing of the glyph, minted once for the whole gesture. */
  readonly ids: readonly LayerCornerIds[];
  readonly corner: CornerGeometry;
  readonly pressed: Point2D;
  /** Each drawing and its corner's point, which shift-font checked match and line up when the gesture began. */
  readonly verified: readonly CornerTarget[];
  /** Each drawing's radius as the gesture began, in the order of the widget's targets. */
  readonly originals: readonly (number | null)[];
  /** The radius shift-font kept for the latest accepted request. */
  radius: number;
}

/**
 * Drags the dot inside a selected corner to round it, or back to sharp at zero.
 *
 * @remarks
 * Runs before Selection, Resize, Rotate, BendCurve and Translate, so a press on
 * the dot never starts one of them. The radius follows the pointer's motion
 * along the corner's bisector from where it went down, so the dot does not jump.
 * Each frame replaces one request on a {@link GlyphLayerEdit}, which shift-font
 * applies to every drawing of the glyph or none; a refused frame leaves the last
 * accepted one showing. Finishing is one undo entry, a gesture that ends with every
 * drawing at its starting radius leaves none, and a cancel restores every base.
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
      session.verified,
    );
    if (!accepted) return true;

    // shift-font keeps every radius it accepts recognisable as a fillet (its
    // corner tests pin that), and nothing but this gesture edits the layer while
    // it runs, so a null read-back is unreachable through editor input. Cancelling
    // is the safe answer if it ever happens.
    const kept = this.#keptRadius(session);
    if (kept === null) {
      this.#abandon(ctx);
      return true;
    }

    session.radius = kept;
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
    const { targets } = widget;
    const edit = widget.layer.beginEdit(targets.slice(1).map((target) => target.layer));
    this.#done = ctx.onCancel(() => edit.cancel());
    this.#session = {
      edit,
      widget,
      node: widget.node,
      pointId: widget.pointId,
      ids: targets.map((target) => ({
        layerId: target.layer.id,
        ids: { controlIn: mintPointId(), controlOut: mintPointId(), end: mintPointId() },
      })),
      corner: widget.corner,
      pressed: ctx.editor.toLocal(widget.node, event.origin.scene),
      verified: targets.map((target) => ({ layerId: target.layer.id, pointId: target.pointId })),
      originals: targets.map(acceptedRadius),
      radius: widget.corner.radius,
    };
    ctx.setState({ type: "rounding", offset: widget.offset, targets });
  }

  /** The radius the previewed layer holds for the corner, which shift-font clamped, or null when it no longer reads as a corner. */
  #keptRadius(session: RadiusSession): number | null {
    const [active] = session.widget.targets;
    return active ? acceptedRadius(active) : null;
  }

  /** Drops the gesture and its preview, for a corner shift-font no longer recognises or a drawing another change reached. */
  #abandon(ctx: ToolContext<SelectState, Select>): void {
    this.#session?.edit.cancel();
    if (this.#done) this.#done();
    this.#cleanup();
    ctx.setState({ type: "ready" });
  }

  /** Whether every drawing ended at the radius it began with. */
  #unchanged(session: RadiusSession): boolean {
    return session.widget.targets.every((target, index) => {
      const original = session.originals[index] ?? null;
      const final = acceptedRadius(target);
      if (original === null || final === null) return false;

      return Math.abs(final - original) < SAME_RADIUS;
    });
  }

  /** Commits the gesture, unless it ended where it began in every drawing. */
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

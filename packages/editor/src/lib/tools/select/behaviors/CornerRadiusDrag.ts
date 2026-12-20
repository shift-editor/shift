import { mintPointId, type CornerIds, type PointId } from "@shift/types";
import type { Point2D } from "@shift/geo";
import type { CornerGeometry } from "@shift/wasm/protocol";
import type { ToolContext } from "../../core/Behavior";
import type { DragEvent, DragStartEvent } from "../../core/GestureDetector";
import type { GlyphLayerEdit } from "../../../model/GlyphLayerEdit";
import { draggedRadius, type CornerWidgetProps } from "../CornerWidget";
import type { Select } from "../Select";
import type { SelectBehavior, SelectState } from "../types";
import type { GlyphNode } from "../../../../types/node";

/** A radius gesture in flight: its edit, and the corner as the gesture began. */
interface RadiusSession {
  readonly edit: GlyphLayerEdit;
  readonly node: GlyphNode;
  readonly pointId: PointId;
  readonly ids: CornerIds;
  readonly corner: CornerGeometry;
  readonly pressed: Point2D;
  radius: number;
}

/**
 * Drags the dot inside a selected corner to round it, or back to sharp at zero.
 *
 * @remarks
 * Runs before Selection, Resize, Rotate, BendCurve and Translate, so a press on
 * the dot never starts one of them. The radius follows the pointer's motion
 * along the corner's bisector from where it went down, so the dot does not jump.
 * Each frame replaces one request on a {@link GlyphLayerEdit}; finishing is one
 * undo entry, a gesture that ends at its starting radius leaves none, and a
 * cancel restores the base.
 */
export class CornerRadiusDrag implements SelectBehavior {
  #session: RadiusSession | null = null;
  #done: (() => void) | null = null;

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

    const pointer = ctx.editor.toLocal(session.node, event.coords.scene);
    session.radius = draggedRadius(session.corner, session.pressed, pointer);
    session.edit.setCornerRadius(session.pointId, session.radius, session.ids);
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
    const edit = widget.layer.beginEdit();
    this.#done = ctx.onCancel(() => edit.cancel());
    this.#session = {
      edit,
      node: widget.node,
      pointId: widget.pointId,
      ids: { controlIn: mintPointId(), controlOut: mintPointId(), end: mintPointId() },
      corner: widget.corner,
      pressed: ctx.editor.toLocal(widget.node, event.origin.scene),
      radius: widget.corner.radius,
    };
    ctx.setState({ type: "rounding" });
  }

  /** Commits the gesture, unless it ended where it began. */
  #settle(session: RadiusSession): void {
    const unchanged = session.radius === session.corner.radius;
    if (unchanged) {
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

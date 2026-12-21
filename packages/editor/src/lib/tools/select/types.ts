import type { Point2D, Rect2D } from "@shift/geo";
import type { AnchorId, PointId, SegmentId, SelectableId } from "@shift/types";
import type { BoundingRectEdge } from "./cursor";
import type { CornerHandle } from "./BoundingBox";
import type { Behavior } from "../core/Behavior";
import type { Select } from "./Select";
import type { PositionGuide } from "../../../types/positionEdit";
import type { GridSnap } from "../../model/positions/GridSnap";
import type { LocalBounds } from "../../../types/coordinates";
import type { CornerWidgetTarget } from "../../../types/cornerWidget";

export interface DragTarget {
  pointIds: PointId[];
  anchorIds: AnchorId[];
}

/** Tracks the start and current positions of a marquee drag. */
export interface BrushingDrag {
  startPos: Point2D;
  currentPos: Point2D;
  initialSelection: readonly SelectableId[];
}

/** Live state of a point-translate drag, including accumulated delta for undo grouping. */
export interface TranslateDrag {
  /** Shift from the latest processed drag sample, not the global keyboard state. */
  shiftKey: boolean;
  /** Cmd (Ctrl off macOS) from the latest drag sample; suspends position snapping while held. */
  accelKey: boolean;
  startPos: Point2D;
  lastPos: Point2D;
  totalDelta: Point2D;
  /** Glyph-local feedback from the latest preview; empty when snapping is inactive. */
  guides: readonly PositionGuide[];
}

/** Grid snapping for a moved transform target, frozen when the move starts. */
export interface TransformGridSnap {
  /** The target's grid origin at the start of the move, in the selection node's units. */
  readonly origin: Point2D;
  readonly snap: GridSnap;
}

/** Live state of a bounding-box resize operation, capturing the original geometry for proportional scaling. */
export interface ResizeDrag {
  edge: Exclude<BoundingRectEdge, null>;
  startPos: Point2D;
  lastPos: Point2D;
  /** Original selection bounds in scene coordinates, used for pointer measurements. */
  initialBounds: Rect2D;
  /** Original target-position bounds in glyph-local coordinates, used for transform pivots. */
  localBounds: LocalBounds;
  /** Scene-space pivot chosen for the latest resize sample. */
  anchorPoint: Point2D;
  uniformScale: boolean;
  /** Whether the latest X scale is negative; zero is unflipped. */
  flipX: boolean;
  /** Whether the latest Y scale is negative; zero is unflipped. */
  flipY: boolean;
}

/** Live state of a rotation drag, tracking angles and initial point positions for the transform. */
export interface RotateDrag {
  corner: CornerHandle;
  startPos: Point2D;
  lastPos: Point2D;
  /** Rotation pivot in the node's units; angles are measured around it in the same units. */
  center: Point2D;
  startAngle: number;
  currentAngle: number;
  shiftKey: boolean;
}

export interface BendDrag {
  t: number;
  startPos: Point2D;
  controlOneId: PointId;
  controlTwoId: PointId;
  /** On-curve start of the segment; the anchor of control one. */
  anchorStart: Point2D;
  /** On-curve end of the segment; the anchor of control two. */
  anchorEnd: Point2D;
  initialControlOne: Point2D;
  initialControlTwo: Point2D;
  segmentId: SegmentId;
}

/**
 * State machine for the select tool.
 *
 * - `idle` -- no glyph loaded or tool not active.
 * - `ready` -- listening for clicks or drags.
 * - `selecting` -- marquee rectangle being drawn.
 * - `translating` -- dragging selected points.
 * - `resizing` -- dragging a bounding-box edge handle.
 * - `rotating` -- dragging a bounding-box corner to rotate.
 * - `bending` -- dragging a curve segment.
 * - `rounding` -- dragging a corner's radius dot, held `offset` units past the fillet's circle centre along the bisector,
 *   rounding the corner in each of `targets`, the glyph's drawings.
 */
export type SelectState =
  | { type: "idle" }
  | { type: "ready" }
  | { type: "brushing"; selection: BrushingDrag }
  | { type: "translating"; translate: TranslateDrag }
  | { type: "resizing"; resize: ResizeDrag }
  | { type: "rotating"; rotate: RotateDrag }
  | { type: "bending"; bend: BendDrag }
  | { type: "rounding"; offset: number; targets: readonly CornerWidgetTarget[] };

export type SelectBehavior<TTool = Select> = Behavior<SelectState, TTool>;

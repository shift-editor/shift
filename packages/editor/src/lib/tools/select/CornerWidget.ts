import type { Point2D } from "@shift/geo";
import { cornerAt, type Contour } from "@shift/glyph-state";
import { SCREEN_HIT_RADIUS } from "../../editor/rendering/constants";
import type { CornerGeometry } from "@shift/wasm/protocol";
import type { ContourId, PointId } from "@shift/types";
import type { Editor } from "../../editor/Editor";
import type { Canvas } from "../../editor/rendering/Canvas";
import { CanvasItem } from "../../editor/rendering/CanvasItem";
import { localPoint } from "../../editor/spaces";
import type { Coordinates, LocalPoint, ScreenPoint } from "../../../types/coordinates";
import type { GlyphLayer } from "../../model/Glyph";
import type { GlyphNode } from "../../../types/node";
import { objectIsKindOf } from "../../../types/object";
import { track } from "../../signals/index";
import type { Select } from "./Select";

/** Sizes of the corner-radius dot, in screen pixels. */
export const CORNER_WIDGET_STYLE = {
  radiusPx: 4,
  hitRadiusPx: 8,
  /** How far inside a sharp corner the dot sits, so it clears the corner point. */
  restOffsetPx: 16,
  widthPx: 1.25,
} as const;

/** How far inside two hit areas' touching distance still counts as separate, in screen pixels. */
const OVERLAP_TOLERANCE_PX = 1e-3;

/** The selected corner, its radius widget, and the layer it edits. */
export interface CornerWidgetProps {
  readonly layer: GlyphLayer;
  readonly node: GlyphNode;
  readonly pointId: PointId;
  readonly contourId: ContourId;
  readonly corner: CornerGeometry;
  /** Where the dot sits, in the node's units. */
  readonly center: LocalPoint;
  readonly screenCenter: ScreenPoint;
  /** How many of the node's units one screen pixel spans. */
  readonly unitsPerPixel: number;
}

/**
 * The dot inside a selected line–line corner that rounds it when dragged.
 *
 * @remarks
 * It shows only for exactly one selected corner point of the edited layer in a
 * font with a single master. The dot sits on the corner's bisector, `r / sin(α/2)`
 * from the vertex (the fillet's circle centre) plus a screen-sized rest offset,
 * so a drag along the bisector changes the radius linearly.
 */
export class CornerWidget extends CanvasItem<CornerWidgetProps> {
  readonly #editor: Editor;

  constructor(select: Select) {
    super();
    this.#editor = select.editor;
  }

  protected props(): CornerWidgetProps | null {
    const editor = this.#editor;
    track(editor.selection.stateCell);
    const ids = editor.selection.ids;
    const [selected] = ids;
    if (ids.length !== 1 || selected === undefined) return null;

    const object = editor.object(selected);
    if (!objectIsKindOf(object, "point")) return null;

    const layer = object.layer;
    if (!layer || !editor.isEditingLayer(layer)) return null;
    if (editor.font.sourcesCell.value.length !== 1) return null;

    const geometry = layer.geometryCell.value;
    const contour = geometry.contour(object.contourId);
    if (!contour) return null;

    const index = contour.points.findIndex((point) => point.id === object.pointId);
    const corner = cornerAt(contour, index);
    if (corner.kind === "unsupported") return null;

    editor.camera.trackViewportTransform();
    const unitsPerPixel = Math.abs(editor.hitRadiusIn(object.node)) / editor.hitRadius;
    const center = widgetCenter(corner.geometry, unitsPerPixel);
    if (hitAreaOverlapsPoint(geometry.contours, center, unitsPerPixel)) return null;

    const screenCenter = editor.sceneToScreen(editor.toScene(object.node, center));
    return {
      layer,
      node: object.node,
      pointId: object.pointId,
      contourId: object.contourId,
      corner: corner.geometry,
      center,
      screenCenter,
      unitsPerPixel,
    };
  }

  /** The widget's props when `coords` is on its dot. */
  hit(coords: Coordinates): CornerWidgetProps | null {
    const props = this.propsSnapshot();
    if (!props) return null;

    const dx = coords.screen.x - props.screenCenter.x;
    const dy = coords.screen.y - props.screenCenter.y;
    const reach = CORNER_WIDGET_STYLE.hitRadiusPx;
    return dx * dx + dy * dy <= reach * reach ? props : null;
  }

  draw(canvas: Canvas): void {
    const props = this.propsCell.value;
    if (!props) return;

    canvas.withScreenSpace((screen) => {
      const { theme } = screen;
      const { radiusPx, widthPx } = CORNER_WIDGET_STYLE;
      screen.circle(props.screenCenter, radiusPx, theme.handle.corner.idle.fill);
      screen.strokeCircle(props.screenCenter, radiusPx, theme.segment.selectedColor, widthPx);
    });
  }
}

/**
 * Whether the dot's hit area overlaps the hit area of any point or handle of
 * `contour`, so a press there could not tell which of them it meant.
 *
 * @remarks
 * Both areas are discs of the same screen radius, so they overlap when their
 * centres are closer than twice that radius. The tolerance keeps the corner's own
 * point, which sits exactly that far from a sharp corner's dot, from hiding it.
 */
function hitAreaOverlapsPoint(
  contours: readonly Contour[],
  center: LocalPoint,
  unitsPerPixel: number,
): boolean {
  const separation = (CORNER_WIDGET_STYLE.hitRadiusPx + SCREEN_HIT_RADIUS) * unitsPerPixel;
  const limit = separation - OVERLAP_TOLERANCE_PX * unitsPerPixel;
  return contours.some((contour) =>
    contour.points.some((point) => Math.hypot(point.x - center.x, point.y - center.y) < limit),
  );
}

/** Where the dot sits for `corner`, in the node's units. */
function widgetCenter(corner: CornerGeometry, unitsPerPixel: number): LocalPoint {
  const reach = corner.radius / Math.sin(corner.interiorAngle / 2) + restOffset(unitsPerPixel);
  return localPoint(
    corner.vertexX + corner.bisectorX * reach,
    corner.vertexY + corner.bisectorY * reach,
  );
}

function restOffset(unitsPerPixel: number): number {
  return CORNER_WIDGET_STYLE.restOffsetPx * unitsPerPixel;
}

/**
 * The radius a pointer at `pointer` asks for, measured from where the drag began.
 *
 * @remarks
 * The request is not limited here: shift-font clamps it to what the corner's
 * edges allow, and {@link acceptedRadius} reads back what it kept.
 *
 * @param corner - The corner as the gesture began.
 * @param pressed - Where the pointer went down, in the node's units.
 * @param pointer - Where the pointer is now, in the node's units.
 */
export function requestedRadius(
  corner: CornerGeometry,
  pressed: Point2D,
  pointer: Point2D,
): number {
  const along = (point: Point2D): number =>
    (point.x - corner.vertexX) * corner.bisectorX + (point.y - corner.vertexY) * corner.bisectorY;
  return corner.radius + (along(pointer) - along(pressed)) * Math.sin(corner.interiorAngle / 2);
}

/**
 * The radius shift-font kept for the corner at `pointId` in `layer`'s current
 * geometry, or null when the point is no longer a recognised corner.
 */
export function acceptedRadius(
  layer: GlyphLayer,
  contourId: ContourId,
  pointId: PointId,
): number | null {
  const contour = layer.geometryCell.peek().contour(contourId);
  if (!contour) return null;

  const index = contour.points.findIndex((point) => point.id === pointId);
  const corner = cornerAt(contour, index);
  if (corner.kind === "unsupported") return null;

  return corner.geometry.radius;
}

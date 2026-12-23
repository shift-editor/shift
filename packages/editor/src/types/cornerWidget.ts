import type { ContourId, PointId } from "@shift/types";
import type { GlyphLayer } from "../lib/model/Glyph";

/** The stretch of a corner's bisector, as distances from the vertex, where a point's hit area blocks the radius dot. */
export interface BlockedSpan {
  readonly from: number;
  readonly to: number;
}

/** A drawing a corner edit reaches, with the corner's point in it. */
export interface CornerWidgetTarget {
  readonly layer: GlyphLayer;
  readonly pointId: PointId;
  readonly contourId: ContourId;
}

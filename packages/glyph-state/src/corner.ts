import { geometry as rules } from "@shift/wasm";
import type { Corner } from "@shift/wasm/protocol";
import type { NewPoint } from "./Point";
import type { ContourGeometry } from "./types/contour";

/**
 * What the point at `index` is as a corner, and how far it may round, as
 * shift-font decides it (`ContourShape::corner_at`).
 *
 * @remarks
 * A corner is a point between two lines, or one end of the circular fillet that
 * rounds such a point; anything else, or an index past the contour, is
 * `unsupported`. One call crosses into the module with the contour's point
 * types and coordinates.
 *
 * @param contour - Ordered points and closure.
 * @param index - The point's position in `contour.points`.
 */
export function cornerAt<TPoint extends NewPoint>(
  contour: ContourGeometry<TPoint>,
  index: number,
): Corner {
  const coordinates: number[] = [];
  for (const point of contour.points) coordinates.push(point.x, point.y);

  return rules.cornerAt(
    {
      closed: contour.closed,
      pointTypes: contour.points.map((point) => point.pointType),
      coordinates,
    },
    index,
  );
}

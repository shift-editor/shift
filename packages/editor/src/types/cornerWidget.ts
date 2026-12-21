/** The stretch of a corner's bisector, as distances from the vertex, where a point's hit area blocks the radius dot. */
export interface BlockedSpan {
  readonly from: number;
  readonly to: number;
}

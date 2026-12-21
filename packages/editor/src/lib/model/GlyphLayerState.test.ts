import { describe, expect, it } from "vitest";
import { effect, track } from "../signals";
import type { AnchorId, ContourId, GlyphState, LayerId, PointId } from "@shift/types";
import { GlyphLayerState } from "./GlyphLayerState";

const contourId = (index: number): ContourId => `contour-${index}` as ContourId;
const pointId = (index: number): PointId => `point-${index}` as PointId;
const anchorId = (index: number): AnchorId => `anchor-${index}` as AnchorId;
const layerId = (index: number): LayerId => `layer-${index}` as LayerId;

function layerState(): GlyphState {
  return {
    layerId: layerId(1),
    structure: {
      contours: [
        {
          id: contourId(1),
          closed: false,
          points: [
            { id: pointId(1), pointType: "onCurve", smooth: false },
            { id: pointId(2), pointType: "onCurve", smooth: false },
          ],
        },
      ],
      anchors: [{ id: anchorId(1), name: "top" }],
      components: [],
    },
    values: new Float64Array([500, 10, 20, 30, 40, 300, 400]),
  };
}

function curvedLayerState(): GlyphState {
  return {
    layerId: layerId(1),
    structure: {
      contours: [
        {
          id: contourId(1),
          closed: false,
          points: [
            { id: pointId(1), pointType: "onCurve", smooth: false },
            { id: pointId(2), pointType: "offCurve", smooth: false },
            { id: pointId(3), pointType: "onCurve", smooth: false },
          ],
        },
      ],
      anchors: [],
      components: [],
    },
    values: new Float64Array([600, 0, 0, -100, 100, 200, 0]),
  };
}

function pointPosition(state: GlyphLayerState, pointId: PointId) {
  const position = state.positionsFor([{ kind: "point", id: pointId }])[0];
  const point = state.geometry.point(pointId);

  return {
    source: position && { x: position.x, y: position.y },
    geometry: point && { x: point.x, y: point.y },
  };
}

describe("glyph layer geometry follows coordinate patches", () => {
  it("keeps layer positions and geometry lookup in sync after a position patch", () => {
    const state = new GlyphLayerState(layerState());

    state.patchPositions([{ kind: "point", id: pointId(2), x: 75, y: 125 }]);

    expect(pointPosition(state, pointId(2))).toEqual({
      source: { x: 75, y: 125 },
      geometry: { x: 75, y: 125 },
    });
  });

  it("invalidates geometry that was read before a position patch", () => {
    const state = new GlyphLayerState(layerState());

    expect(state.geometry.point(pointId(2))).toMatchObject({ x: 30, y: 40 });

    state.patchPositions([{ kind: "point", id: pointId(2), x: 75, y: 125 }]);

    expect(pointPosition(state, pointId(2))).toEqual({
      source: { x: 75, y: 125 },
      geometry: { x: 75, y: 125 },
    });
  });

  it("keeps contour points and all-points geometry fresh after a position patch", () => {
    const state = new GlyphLayerState(layerState());

    expect(state.geometry.contours[0]?.points[1]).toMatchObject({
      id: pointId(2),
      x: 30,
      y: 40,
    });

    state.patchPositions([{ kind: "point", id: pointId(2), x: 75, y: 125 }]);

    expect(state.geometry.contours[0]?.points[1]).toMatchObject({
      id: pointId(2),
      x: 75,
      y: 125,
    });
    expect(state.geometry.allPoints.find((point) => point.id === pointId(2))).toMatchObject({
      x: 75,
      y: 125,
    });
  });

  it("keeps anchor positions and geometry lookup in sync after an anchor patch", () => {
    const state = new GlyphLayerState(layerState());

    state.patchPositions([{ kind: "anchor", id: anchorId(1), x: 330, y: 440 }]);

    expect(state.positionsFor([{ kind: "anchor", id: anchorId(1) }])[0]).toMatchObject({
      x: 330,
      y: 440,
    });
    expect(state.geometry.anchor(anchorId(1))).toMatchObject({
      x: 330,
      y: 440,
    });
  });

  it("updates source metrics derived from point coordinates", () => {
    const state = new GlyphLayerState(layerState());

    state.patchPositions([
      { kind: "point", id: pointId(1), x: -25, y: 20 },
      { kind: "point", id: pointId(2), x: 75, y: 125 },
    ]);

    expect(state.bounds).toEqual({
      min: { x: -25, y: 20 },
      max: { x: 75, y: 125 },
    });
    expect(state.sidebearings).toEqual({ lsb: -25, rsb: 425 });
  });

  it("keeps packed metrics consistent with tight glyph geometry", () => {
    const state = new GlyphLayerState(curvedLayerState());

    expect(state.bounds).toEqual(state.geometry.bounds);
    expect(state.bounds?.min.x).toBeCloseTo(-25);
    expect(state.sidebearings.lsb).toBeCloseTo(-25);
    expect(state.sidebearings.rsb).toBe(400);
  });

  it("serializes patched coordinates into state values", () => {
    const state = new GlyphLayerState(layerState());

    state.patchPositions([
      { kind: "point", id: pointId(2), x: 75, y: 125 },
      { kind: "anchor", id: anchorId(1), x: 330, y: 440 },
    ]);

    expect([...state.state.values]).toEqual([500, 10, 20, 75, 125, 330, 440]);
  });

  it("keeps the xAdvance signal fresh after replacing packed values", () => {
    const state = new GlyphLayerState(layerState());
    const xAdvance = state.xAdvanceCell;
    const sidebearings = state.sidebearingsCell;

    expect(xAdvance.peek()).toBe(500);
    expect(sidebearings.peek()).toEqual({ lsb: 10, rsb: 470 });

    state.replaceValues(new Float64Array([650, 10, 20, 30, 40, 300, 400]));

    expect(xAdvance.peek()).toBe(650);
    expect(state.xAdvance).toBe(650);
    expect(sidebearings.peek()).toEqual({ lsb: 10, rsb: 620 });
    expect(state.sidebearings).toEqual({ lsb: 10, rsb: 620 });
  });

  it("invalidates the layer-buffer dependency when advance changes", () => {
    const state = new GlyphLayerState(layerState());
    const observed: number[] = [];
    const subscription = effect(() => {
      track(state.buffersChangedCell);
      observed.push(state.xAdvance);
    });

    state.replaceValues(new Float64Array([650, 10, 20, 30, 40, 300, 400]));

    expect(observed).toEqual([500, 650]);
    subscription.dispose();
  });

  it("does not invalidate contour coordinates when only advance changes", () => {
    const state = new GlyphLayerState(layerState());
    const observed: number[] = [];
    const subscription = effect(() => {
      observed.push(state.buffers.contours[0]!.valuesCell.value[0] ?? NaN);
    });

    state.replaceValues(new Float64Array([650, 10, 20, 30, 40, 300, 400]));

    expect(observed).toEqual([10]);
    subscription.dispose();
  });
});

describe("an edit whose replay on a new base fails", () => {
  it("shows the layer and keeps the base it had, so canceling restores the state before the change", () => {
    const state = new GlyphLayerState(layerState());
    const before = Array.from(state.state.values);
    state.beginEdit(() => {
      throw new Error("replay refused");
    });

    expect(() => state.replaceValues(new Float64Array([500, 10, 20, 31, 41, 300, 400]))).toThrow(
      "replay refused",
    );
    expect(Array.from(state.state.values)).toEqual(before);
    expect(Array.from(state.editBaseCell.peek()!.values)).toEqual(before);

    state.cancelEdit();
    expect(Array.from(state.state.values)).toEqual(before);
  });

  it("restores the patched positions it showed, not the refused ones, when the edit is canceled", () => {
    const state = new GlyphLayerState(layerState());
    let refusing = false;
    state.beginEdit(() => {
      if (refusing) throw new Error("replay refused");
    });
    state.patchPositions([{ kind: "point", id: pointId(2), x: 75, y: 125 }]);
    const shown = Array.from(state.state.values);

    refusing = true;
    expect(() => state.replaceValues(new Float64Array([500, 10, 20, 31, 41, 300, 400]))).toThrow(
      "replay refused",
    );

    expect(Array.from(state.state.values)).toEqual(shown);

    state.cancelEdit();
    expect(Array.from(state.state.values)).toEqual(Array.from(layerState().values));
  });
});

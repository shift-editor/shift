import type { GlyphLayer } from "../lib/model/Glyph";
import type { GlyphLayerState } from "../lib/model/GlyphLayerState";

/** A layer an edit changes together with the layer that opened it, and the state the edit holds for it. */
export interface CompanionLayer {
  readonly layer: GlyphLayer;
  readonly state: GlyphLayerState;
}

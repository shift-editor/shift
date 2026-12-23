import type {
  ClipboardImporter,
  ClipboardOffer,
  ContourContent,
  ImportContext,
  ImportOutcome,
  PointContent,
} from "../types";
import { loadEngine } from "../../wasm/engine";
import type { ContourPoints } from "../../wasm/engineModule";

/** Element tags that start a pasted SVG fragment. */
const SVG_ELEMENT = /<(svg|path|rect|circle|ellipse|line|polyline|polygon|g)[\s/>]/;

/** Text made only of what SVG path data is made of. */
const PATH_DATA = /^[MmZzLlHhVvCcSsQqTtAa0-9\s,.\-+eE]+$/;

/**
 * Imports SVG from the clipboard: whole documents and fragments as design
 * tools copy them, and bare path data.
 *
 * @remarks
 * TypeScript only recognises SVG-looking text. shift-font reads it, in the
 * window's engine module, which this loads on first use.
 */
export class SvgImporter implements ClipboardImporter {
  readonly id = "svg";

  pick(offers: readonly ClipboardOffer[]): ClipboardOffer | null {
    return (
      offers.find((offer) => offer.text !== undefined && this.canImportText(offer.text)) ?? null
    );
  }

  async import(offer: ClipboardOffer, context: ImportContext): Promise<ImportOutcome> {
    if (offer.text === undefined) return { kind: "unsupported" };
    return this.importText(offer.text, context.unitsPerEm);
  }

  canImportText(text: string): boolean {
    const trimmed = text.trim();
    return SVG_ELEMENT.test(trimmed) || looksLikePathData(trimmed);
  }

  /**
   * Contours from SVG text.
   *
   * @remarks
   * A document or fragment is fitted to `unitsPerEm`, y up, with its left
   * and bottom edges at 0. Bare path data keeps its own units and its y
   * axis, unscaled.
   */
  async importText(text: string, unitsPerEm: number): Promise<ImportOutcome> {
    const trimmed = text.trim();
    if (looksLikePathData(trimmed)) return this.#importPathData(trimmed);
    if (!SVG_ELEMENT.test(trimmed)) return { kind: "unsupported" };

    const { svgPaths } = await loadEngine();
    try {
      const imported = svgPaths.svgDocumentContours({ codeUnits: codeUnits(trimmed) }, unitsPerEm);
      return {
        kind: "content",
        content: { contours: imported.contours.map(contourContent) },
        skipped: imported.skipped,
      };
    } catch (error) {
      return documentFailure(error);
    }
  }

  async #importPathData(pathData: string): Promise<ImportOutcome> {
    const { svgPaths } = await loadEngine();
    const parsed = svgPaths.svgPathContours({ codeUnits: codeUnits(pathData) });
    if (!parsed || parsed.length === 0) return { kind: "unsupported" };

    return {
      kind: "content",
      content: { contours: parsed.map(contourContent) },
      skipped: false,
    };
  }
}

function looksLikePathData(text: string): boolean {
  return PATH_DATA.test(text) && /[MmLlCcQqSsAa]/.test(text);
}

function codeUnits(text: string): number[] {
  return Array.from({ length: text.length }, (_, index) => text.charCodeAt(index));
}

/** A failure Rust returned from `svgDocumentContours`, as `PackError` carries it. */
function failureKind(error: unknown): string | null {
  if (!(error instanceof Error) || error.name !== "PackError") return null;

  const { kind } = error as Error & { kind?: unknown };
  return typeof kind === "string" ? kind : null;
}

/** What a failed document read means for the paste; anything but a typed failure is a bug. */
function documentFailure(error: unknown): ImportOutcome {
  switch (failureKind(error)) {
    case "onlyUnsupported":
      return { kind: "unsupported" };
    case "malformed":
    case "shapeless":
      return { kind: "invalid" };
    default:
      throw error;
  }
}

/** One parsed subpath as portable content; every point is a corner. */
function contourContent(contour: ContourPoints): ContourContent {
  const points: PointContent[] = contour.pointTypes.map((pointType, index) => ({
    x: contour.coordinates[index * 2]!,
    y: contour.coordinates[index * 2 + 1]!,
    pointType,
    smooth: false,
  }));
  return { points, closed: contour.closed };
}

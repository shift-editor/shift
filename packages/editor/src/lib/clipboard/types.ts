import type { PointType } from "@shift/types";
import type { Rect2D } from "@shift/geo";

export type { PasteResult } from "../../types/bridge";

/** A point's portable geometry without its source identity. */
export type PointContent = {
  x: number;
  y: number;
  pointType: PointType;
  smooth: boolean;
};

/** A contour's portable geometry without its source identity. */
export type ContourContent = {
  points: PointContent[];
  closed: boolean;
};

/**
 * Portable Shift content detached from live editor state.
 *
 * @remarks
 * `ShiftContent` contains enough geometry to reconstruct editable contours in
 * another layer, document, or clipboard round trip. It does not carry live
 * glyph, layer, contour, point, node, or scene ids; those are minted by the
 * destination when content is pasted or otherwise inserted.
 */
export type ShiftContent = {
  contours: ContourContent[];
};

/**
 * Versioned envelope written to the system clipboard as JSON.
 * The `format` discriminant lets the editor distinguish its own data from
 * arbitrary text during paste.
 */
export type ClipboardPayload = {
  version: 1;
  format: "shift/glyph-data";
  content: ShiftContent;
  metadata: {
    bounds: Rect2D;
    sourceGlyph?: string;
    sourceApp: "shift";
    timestamp: number;
  };
};

/**
 * One offered OS clipboard representation. The current Electron bridge only
 * exposes text, but the shape leaves room for image bytes and richer MIME
 * payloads without changing the editor paste API.
 */
export interface ClipboardOffer {
  readonly mimeType: string;
  readonly text?: string;
  readonly bytes?: Uint8Array;
}

export type ClipboardSource = "shift" | "svg" | "fontra" | "glyphs" | "image";

/**
 * Why pasted content could not be used, or all of it was not:
 * - `html-only`: the clipboard offers HTML and no plain text, as Figma's
 *   plain copy does.
 * - `unsupported`: it offers something no importer reads.
 * - `invalid-svg`: it holds SVG that is malformed or draws no shape.
 * - `partial`: content came in without the text, images or symbols the SVG
 *   also held.
 * - `no-destination`: the clipboard held content, but there was no drawing to
 *   insert it into: no open glyph, several glyphs, or a location between
 *   masters.
 */
export type PasteNoticeKind =
  | "html-only"
  | "unsupported"
  | "invalid-svg"
  | "partial"
  | "no-destination";

/**
 * Something a paste has to say about what was on the clipboard. Each paste
 * makes a new notice, so one repeated is still seen as new.
 */
export interface PasteNotice {
  readonly kind: PasteNoticeKind;
}

/** Content {@link Clipboard.read} found on the system clipboard. */
export interface ClipboardContent {
  readonly kind: "content";
  readonly content: ShiftContent;
  readonly source: ClipboardSource;
  /** Whether part of an external document was left out. */
  readonly skipped: boolean;
  /** The clipboard text this came from, which tells pasting the same content again from new content. */
  readonly key: string;
  /** Where this paste lands, from how often the same content has been pasted before. */
  readonly offset: { x: number; y: number };
}

/** What {@link Clipboard.read} found on the system clipboard. */
export type ClipboardReadResult =
  | { kind: "empty" }
  | ClipboardContent
  | {
      kind: "unsupported";
      offeredTypes: readonly string[];
      reason: Exclude<PasteNoticeKind, "partial" | "no-destination">;
    };

/** What an importer needs to know about where its content is going. */
export interface ImportContext {
  /** The units per em of the font the content is pasted into. */
  readonly unitsPerEm: number;
}

/** What a {@link ClipboardImporter} made of an offer. */
export type ImportOutcome =
  | { kind: "content"; content: ShiftContent; skipped: boolean }
  /** The offer is not something this importer reads. */
  | { kind: "unsupported" }
  /** The offer is this importer's format, but cannot be read. */
  | { kind: "invalid" };

export interface ClipboardWriteMetadata {
  readonly sourceGlyph?: string;
}

/**
 * Strategy for importing external clipboard offers (e.g. SVG paths) into the
 * editor's internal clipboard format. Register importers to support additional
 * paste sources.
 */
export interface ClipboardImporter {
  readonly id: ClipboardSource;
  pick(offers: readonly ClipboardOffer[]): ClipboardOffer | null;
  import(offer: ClipboardOffer, context: ImportContext): ImportOutcome | Promise<ImportOutcome>;
}

/**
 * The OS-level clipboard — the boundary between the {@link Clipboard}
 * orchestrator and the app shell. Production wiring uses
 * {@link electronSystemClipboard}; tests inject an in-memory fake.
 */
export interface SystemClipboard {
  writeText(text: string): Promise<void>;
  readText(): Promise<string>;
  /**
   * The MIME types the clipboard offers, such as `text/plain` and `text/html`;
   * none when it is empty. Optional: without it, paste reads text as before
   * and cannot tell HTML-only content from an empty clipboard.
   */
  availableFormats?(): Promise<readonly string[]>;
}

/** Options controlling where pasted content is placed relative to the original. */
export interface PasteOptions {
  offset: { x: number; y: number };
}

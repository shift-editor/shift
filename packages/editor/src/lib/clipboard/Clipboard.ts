import type { Rect2D } from "@shift/geo";
import { Polygon } from "@shift/geo";
import { ValidateClipboard } from "@shift/validation";
import type {
  SystemClipboard,
  ClipboardContent,
  ClipboardImporter,
  ClipboardOffer,
  ClipboardPayload,
  ClipboardReadResult,
  ClipboardWriteMetadata,
  ImportContext,
  PasteNotice,
  PasteNoticeKind,
  ShiftContent,
} from "./types";
import { signal, type Signal, type WritableSignal } from "../signals/signal";
import { SvgImporter } from "./importers/SvgImporter";

const DEFAULT_PASTE_OFFSET = 20;

const EMPTY_BOUNDS: Rect2D = {
  x: 0,
  y: 0,
  width: 0,
  height: 0,
  left: 0,
  top: 0,
  right: 0,
  bottom: 0,
};

interface ClipboardState {
  content: ShiftContent | null;
  bounds: Rect2D | null;
  timestamp: number;
}

/**
 * Clipboard owns OS clipboard IO, serialization, and external format parsing.
 * It returns glyph content to callers; Editor decides how that content mutates
 * the active source.
 */
export class Clipboard {
  readonly #system: SystemClipboard;
  readonly #noticeCell: WritableSignal<PasteNotice | null> = signal<PasteNotice | null>(null, {
    name: "clipboard.notice",
  });
  readonly #importers: ClipboardImporter[] = [];
  #internalState: ClipboardState = {
    content: null,
    bounds: null,
    timestamp: 0,
  };
  #pasteCount = 0;
  /** The external content last pasted, and how many times, so a repeat steps. */
  #external: { key: string; count: number } | null = null;
  /**
   * What the clipboard held the last time it was read or written. Content
   * that differs from it starts over, whether or not it could be pasted.
   */
  #observed: string | null = null;

  constructor(system: SystemClipboard) {
    this.#system = system;
    this.#importers.push(new SvgImporter());
  }

  /**
   * What the latest paste has to say about the clipboard: content it could
   * not use, or part of a document it left out; null before any. Each notice
   * is a new object, so one repeated is still seen as new.
   */
  get noticeCell(): Signal<PasteNotice | null> {
    return this.#noticeCell;
  }

  async write(content: ShiftContent, metadata: ClipboardWriteMetadata = {}): Promise<boolean> {
    if (!content || content.contours.length === 0) return false;

    const bounds = Polygon.boundingRect(content.contours.flatMap((c) => c.points)) ?? EMPTY_BOUNDS;
    this.#internalState = { content, bounds, timestamp: Date.now() };
    this.#pasteCount = 0;
    this.#external = null;

    try {
      const payload: ClipboardPayload = {
        version: 1,
        format: "shift/glyph-data",
        content,
        metadata: {
          bounds,
          timestamp: Date.now(),
          sourceApp: "shift",
          // oxlint-disable-next-line shift/no-conditional-spread -- ClipboardPayload is the persisted clipboard format; it stays strict
          ...(metadata.sourceGlyph ? { sourceGlyph: metadata.sourceGlyph } : {}),
        },
      };

      const text = JSON.stringify(payload);
      this.#observed = text;
      await this.#system.writeText(text);

      return true;
    } catch {
      return false;
    }
  }

  /**
   * Reads the system clipboard: Shift's own content, an external format an
   * importer reads, or why neither.
   *
   * @remarks
   * Only reading the system clipboard falls back to this session's own last
   * copy. An importer that cannot read what it was given says so in the
   * result; it never turns into the stale copy.
   *
   * @param context - Where the content is going, which importers fit it to.
   */
  async read(context: ImportContext): Promise<ClipboardReadResult> {
    const text = await this.#readText();
    if (text === null) return this.#lastCopy();

    this.#observe(text);
    const native = tryDeserialize(text);
    if (native) return this.#shiftContent(native, text);

    const offers = this.#offersFromText(text);
    let unreadable = false;
    for (const importer of this.#importers) {
      const offer = importer.pick(offers);
      if (!offer) continue;

      const outcome = await importer.import(offer, context);
      switch (outcome.kind) {
        case "content":
          return {
            kind: "content",
            content: outcome.content,
            source: importer.id,
            skipped: outcome.skipped,
            key: text,
            offset: stepOffset(this.#externalPastes(text)),
          };
        case "invalid":
          unreadable = true;
          break;
        case "unsupported":
          break;
      }
    }

    const offeredTypes = offers.map((offer) => offer.mimeType);
    if (unreadable) return this.#unsupported(offeredTypes, "invalid-svg");
    if (text.trim().length > 0) return this.#unsupported(offeredTypes, "unsupported");

    // The text cannot decide the outcome, so what else is offered does.
    const formats = await this.#listFormats();
    this.#observe(`formats:${formats.join(",")}`);
    if (formats.length === 0) return { kind: "empty" };

    const reason = formats.includes("text/html") ? "html-only" : "unsupported";
    return this.#unsupported(formats, reason);
  }

  /**
   * Says that content was read but there was no drawing to put it in, so
   * nothing was inserted and the next paste lands where this one would have.
   */
  reportNoDestination(): void {
    this.#noticeCell.set({ kind: "no-destination" });
  }

  #unsupported(
    offeredTypes: readonly string[],
    reason: Exclude<PasteNoticeKind, "partial" | "no-destination">,
  ): ClipboardReadResult {
    this.#noticeCell.set({ kind: reason });
    return { kind: "unsupported", offeredTypes, reason };
  }

  /**
   * Counts a paste of `result`'s content once it is inserted, so the next
   * paste of the same content lands one step further on. A paste that failed
   * is not confirmed, and the next one lands where it would have.
   */
  confirmPaste(result: ClipboardContent): void {
    if (result.skipped) this.#noticeCell.set({ kind: "partial" });

    if (result.source === "shift") {
      this.#pasteCount++;
      return;
    }

    this.#external = { key: result.key, count: this.#externalPastes(result.key) + 1 };
  }

  /** @knipclassignore — public clipboard API for edit-session resets. */
  resetPasteOffset(): void {
    this.#pasteCount = 0;
    this.#external = null;
    this.#observed = null;
  }

  /** The clipboard's text; null when it could not be read. */
  async #readText(): Promise<string | null> {
    try {
      return await this.#system.readText();
    } catch {
      return null;
    }
  }

  /**
   * The formats the clipboard offers; none when the host cannot list them,
   * which leaves text paste as it was.
   */
  async #listFormats(): Promise<readonly string[]> {
    try {
      return (await this.#system.availableFormats?.()) ?? [];
    } catch {
      return [];
    }
  }

  /** Starts the paste offsets over when the clipboard holds something other than last time. */
  #observe(key: string): void {
    if (key === this.#observed) return;

    this.#observed = key;
    this.#pasteCount = 0;
    this.#external = null;
  }

  /** This session's last copy, for a clipboard that could not be read. */
  #lastCopy(): ClipboardReadResult {
    const content = this.#internalState.content;
    if (!content) return { kind: "empty" };

    return this.#shiftContent(content, "");
  }

  #shiftContent(content: ShiftContent, key: string): ClipboardReadResult {
    return {
      kind: "content",
      content,
      source: "shift",
      skipped: false,
      key,
      offset: stepOffset(this.#pasteCount + 1),
    };
  }

  /** How many times the external content `key` has been pasted since it last changed. */
  #externalPastes(key: string): number {
    return this.#external?.key === key ? this.#external.count : 0;
  }

  #offersFromText(text: string): readonly ClipboardOffer[] {
    return text.length > 0 ? [{ mimeType: "text/plain", text }] : [];
  }
}

/** `steps` paste offsets down and to the right of where the content came from. */
function stepOffset(steps: number): { x: number; y: number } {
  const distance = DEFAULT_PASTE_OFFSET * steps;
  return { x: distance, y: -distance || 0 };
}

function tryDeserialize(text: string): ShiftContent | null {
  try {
    const payload = JSON.parse(text);
    if (payload.format !== "shift/glyph-data" || payload.version > 1) return null;
    if (!ValidateClipboard.isShiftContent(payload.content)) return null;
    return payload.content;
  } catch {
    return null;
  }
}

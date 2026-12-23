import { describe, it, expect, beforeEach } from "vitest";
import { Clipboard } from "./Clipboard";
import type { ClipboardContent, ImportContext, ShiftContent, SystemClipboard } from "./types";

const CONTEXT: ImportContext = { unitsPerEm: 1000 };

/** A handwritten fixture: one square. */
const SQUARE_SVG = '<svg><rect width="10" height="10"/></svg>';

class MemoryClipboard implements SystemClipboard {
  text = "";
  html = false;

  async availableFormats(): Promise<readonly string[]> {
    const text = this.text.length > 0 ? ["text/plain"] : [];
    return this.html ? [...text, "text/html"] : text;
  }

  async writeText(text: string): Promise<void> {
    this.text = text;
  }

  async readText(): Promise<string> {
    return this.text;
  }
}

const content = (): ShiftContent => ({
  contours: [
    {
      closed: true,
      points: [
        { x: 0, y: 0, pointType: "onCurve", smooth: false },
        { x: 100, y: 0, pointType: "onCurve", smooth: false },
      ],
    },
  ],
});

describe("Clipboard", () => {
  let system: MemoryClipboard;
  let clipboard: Clipboard;

  beforeEach(() => {
    system = new MemoryClipboard();
    clipboard = new Clipboard(system);
  });

  it("writes Shift content as a versioned clipboard payload", async () => {
    const written = await clipboard.write(content());

    expect(written).toBe(true);

    const payload = JSON.parse(system.text);
    expect(payload.format).toBe("shift/glyph-data");
    expect(payload.version).toBe(1);
    expect(payload.content.contours).toHaveLength(1);
    expect(payload.metadata.sourceApp).toBe("shift");
  });

  it("reads Shift clipboard payloads as glyph content", async () => {
    await clipboard.write(content());

    const result = await clipboard.read(CONTEXT);

    expect(result.kind).toBe("content");
    if (result.kind !== "content") return;

    expect(result.source).toBe("shift");
    expect(result.content.contours[0]?.points).toHaveLength(2);
  });

  it("returns unsupported for non-empty text that no importer accepts", async () => {
    await system.writeText("plain text");

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "unsupported" });
    expect(clipboard.noticeCell.peek()?.kind).toBe("unsupported");
  });

  it("returns empty, with nothing to say, for an empty system clipboard", async () => {
    const result = await clipboard.read(CONTEXT);

    expect(result.kind).toBe("empty");
    expect(clipboard.noticeCell.peek()).toBeNull();
  });

  it("explains HTML offered without plain text", async () => {
    system.html = true;

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "html-only" });
    expect(clipboard.noticeCell.peek()?.kind).toBe("html-only");
  });

  it("does not call HTML beside plain text html-only", async () => {
    system.text = "plain text";
    system.html = true;

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "unsupported" });
  });

  it("returns unsupported for a clipboard that offers only an image", async () => {
    system.availableFormats = async () => ["image/png"];

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "unsupported" });
  });

  it("says an SVG that draws nothing cannot be read", async () => {
    system.text = "<svg></svg>";

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "invalid-svg" });
    expect(clipboard.noticeCell.peek()?.kind).toBe("invalid-svg");
  });

  it("does not hand back the last copy when an importer cannot read the clipboard", async () => {
    await clipboard.write(content());
    system.text = "<svg><path d='M0,0 L'";

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "unsupported", reason: "invalid-svg" });
  });

  it("falls back to the last copy when the system clipboard cannot be read", async () => {
    await clipboard.write(content());
    system.readText = async () => {
      throw new Error("clipboard is locked");
    };

    const result = await clipboard.read(CONTEXT);

    expect(result).toMatchObject({ kind: "content", source: "shift" });
  });

  it("gives a new notice object each time, so a repeat is seen", async () => {
    await clipboard.read(CONTEXT);
    system.text = "plain text";
    await clipboard.read(CONTEXT);
    const first = clipboard.noticeCell.peek();
    await clipboard.read(CONTEXT);

    expect(clipboard.noticeCell.peek()).toEqual(first);
    expect(clipboard.noticeCell.peek()).not.toBe(first);
  });

  describe("paste offsets", () => {
    const pastedContent = async (): Promise<ClipboardContent> => {
      const result = await clipboard.read(CONTEXT);
      if (result.kind !== "content") throw new Error(`Expected content, got ${result.kind}`);
      return result;
    };

    it("steps Shift content one offset further each confirmed paste, until reset", async () => {
      await clipboard.write(content());

      const first = await pastedContent();
      expect(first.offset).toEqual({ x: 20, y: -20 });
      clipboard.confirmPaste(first);

      const second = await pastedContent();
      expect(second.offset).toEqual({ x: 40, y: -40 });
      clipboard.confirmPaste(second);

      clipboard.resetPasteOffset();

      expect((await pastedContent()).offset).toEqual({ x: 20, y: -20 });
    });

    it("does not step on a paste that was never confirmed", async () => {
      await clipboard.write(content());

      const first = await pastedContent();
      const again = await pastedContent();

      expect(again.offset).toEqual(first.offset);
    });

    it("lands external content where it says on the first paste, then steps by the offset", async () => {
      system.text = SQUARE_SVG;

      const first = await pastedContent();
      expect(first.source).toBe("svg");
      expect(first.offset).toEqual({ x: 0, y: 0 });
      clipboard.confirmPaste(first);

      const second = await pastedContent();
      expect(second.offset).toEqual({ x: 20, y: -20 });
      clipboard.confirmPaste(second);

      expect((await pastedContent()).offset).toEqual({ x: 40, y: -40 });
    });

    it("starts again at no offset when what was copied changes", async () => {
      system.text = SQUARE_SVG;
      clipboard.confirmPaste(await pastedContent());

      system.text = SQUARE_SVG.replace("10", "20");

      expect((await pastedContent()).offset).toEqual({ x: 0, y: 0 });
    });

    it("does not step external content on a paste that was never confirmed", async () => {
      system.text = SQUARE_SVG;

      await pastedContent();

      expect((await pastedContent()).offset).toEqual({ x: 0, y: 0 });
    });

    it("says when a paste left part of the document out, once it is confirmed", async () => {
      system.text = '<svg><rect width="10" height="10"/><text>Hi</text></svg>';

      const result = await pastedContent();
      expect(result.skipped).toBe(true);
      expect(clipboard.noticeCell.peek()).toBeNull();

      clipboard.confirmPaste(result);
      expect(clipboard.noticeCell.peek()?.kind).toBe("partial");
    });
  });
});

import { describe, expect, it } from "vitest";
import { pasteNoticeMessage } from "./pasteNoticeMessage";

describe("pasteNoticeMessage", () => {
  it.each([
    ["html-only", "Can't paste this format. In Figma, use Copy as SVG."],
    ["unsupported", "Can't paste this format."],
    ["invalid-svg", "Can't read this SVG."],
    ["partial", "Pasted without text, images or symbols."],
    ["no-destination", "Open a glyph and select a master to paste."],
  ] as const)("says what a %s notice means", (kind, message) => {
    expect(pasteNoticeMessage(kind)).toBe(message);
  });
});

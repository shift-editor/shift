import type { PasteNoticeKind } from "@shift/editor/clipboard";

/** What the paste toast says for a notice: why the clipboard could not be used, or what was left out. */
export function pasteNoticeMessage(kind: PasteNoticeKind): string {
  switch (kind) {
    case "html-only":
      return "Can't paste this format. In Figma, use Copy as SVG.";
    case "unsupported":
      return "Can't paste this format.";
    case "invalid-svg":
      return "Can't read this SVG.";
    case "partial":
      return "Pasted without text, images or symbols.";
    case "no-destination":
      return "Open a glyph and select a master to paste.";
  }
}

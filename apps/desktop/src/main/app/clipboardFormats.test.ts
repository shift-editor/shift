import { describe, expect, it } from "vitest";
import { isContentFormat } from "./clipboardFormats";

describe("clipboard formats the host reports", () => {
  it("counts text and HTML as copied content", () => {
    expect(["text/plain", "text/html"].filter(isContentFormat)).toEqual([
      "text/plain",
      "text/html",
    ]);
  });

  it("ignores macOS's Find pasteboard, so an empty clipboard stays empty", () => {
    expect(["electron application/findtext"].filter(isContentFormat)).toEqual([]);
  });
});

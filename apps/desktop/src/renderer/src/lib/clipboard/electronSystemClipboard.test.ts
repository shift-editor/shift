import { describe, expect, it } from "vitest";
import { createSystemClipboard, type HostClipboard } from "./electronSystemClipboard";

/** A host clipboard that lists `formats`, as the preload bridge does. */
function hostOffering(formats: readonly string[]): HostClipboard {
  return {
    writeText: async () => {},
    readText: async () => "",
    availableFormats: async () => formats,
  };
}

describe("the formats the system clipboard offers", () => {
  it("lists what was copied", async () => {
    const clipboard = createSystemClipboard(() => hostOffering(["text/plain", "text/html"]));

    expect(await clipboard.availableFormats?.()).toEqual(["text/plain", "text/html"]);
  });

  it("leaves out macOS's Find pasteboard, so an empty clipboard stays empty", async () => {
    const clipboard = createSystemClipboard(() => hostOffering(["electron application/findtext"]));

    expect(await clipboard.availableFormats?.()).toEqual([]);
  });
});

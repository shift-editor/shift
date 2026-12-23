import type { SystemClipboard } from "@shift/editor/clipboard";
import type { ShiftHost } from "@shared/host/ShiftHost";
import { getShiftHost } from "@/host/shiftHost";

/**
 * The pseudo-format Electron lists for macOS's separate Find pasteboard. It
 * says nothing was copied, so an empty clipboard beside a nonempty Find board
 * would look like content Shift cannot paste.
 */
const FIND_PASTEBOARD = "electron application/findtext";

/** What the preload bridge's clipboard offers {@link createSystemClipboard}. */
export type HostClipboard = ShiftHost["clipboard"];

/**
 * Builds a {@link SystemClipboard} over a host clipboard, resolved lazily per
 * call so importing this module never requires the preload bridge.
 */
export function createSystemClipboard(host: () => HostClipboard): SystemClipboard {
  return {
    writeText(text: string): Promise<void> {
      return host().writeText(text);
    },
    readText(): Promise<string> {
      return host().readText();
    },
    async availableFormats(): Promise<readonly string[]> {
      const formats = await host().availableFormats();
      return formats.filter((format) => format !== FIND_PASTEBOARD);
    },
  };
}

/** Production {@link SystemClipboard} backed by the preload-exposed Shift host. */
export const electronSystemClipboard = createSystemClipboard(() => getShiftHost().clipboard);

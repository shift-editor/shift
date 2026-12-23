/**
 * Pasteboard types that describe the machine, not something copied. Electron
 * lists `electron application/findtext` for macOS's separate Find pasteboard,
 * so an empty clipboard beside a nonempty Find board would look like content
 * Shift cannot paste.
 */
const PSEUDO_FORMATS: ReadonlySet<string> = new Set(["electron application/findtext"]);

/** Whether `format` is something a user copied rather than a pseudo-format of the host. */
export function isContentFormat(format: string): boolean {
  return !PSEUDO_FORMATS.has(format);
}

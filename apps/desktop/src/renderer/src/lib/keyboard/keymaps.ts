import { commandShortcuts, glyphColorCommands } from "@shared/commands";
import { alignSelection, applyBooleanSelection, flipSelection } from "@/lib/editor/sidebarActions";
import { matchChord, normalizeKeyboardEvent } from "./normalize";
import { sidebarShortcuts } from "./sidebarShortcuts";
import type {
  KeyboardCommandHandler,
  KeyBinding,
  KeyContext,
  NormalizedKeyboardEvent,
} from "./types";

/** Text keys belong to the caret only once a click has placed one; a ready text tool keeps canvas shortcuts. */
function isTyping(ctx: KeyContext): boolean {
  return ctx.editor.toolIf("text")?.state.type === "editing";
}

export interface KeymapHandlers {
  activateTemporaryHand: (ctx: KeyContext) => boolean;
  releaseTemporaryHand: (ctx: KeyContext) => boolean;
}

export function createGlobalKeyDownBindings(runCommand: KeyboardCommandHandler): KeyBinding[] {
  return [
    {
      id: "global.toggleAllSourcesForEditing",
      preventDefault: true,
      match: (event) =>
        matchChord(event, {
          key: "e",
          primaryModifier: true,
          shiftKey: false,
          altKey: false,
        }),
      run: (ctx) => ctx.editor.toggleAllSourcesForEditing(),
    },
    {
      id: "global.collapseEditingSources",
      when: (ctx) => !ctx.canvasActive,
      match: (event) => matchChord(event, { key: "Escape" }),
      run: (ctx) => ctx.editor.collapseEditingSources(),
    },
    {
      id: "global.addComponent",
      preventDefault: true,
      match: (event) => matchChord(event, commandShortcuts["glyph.addComponent"]),
      run: async () => {
        await runCommand("glyph.addComponent");
        return true;
      },
    },
    // Control and a digit tags the glyphs, wherever the keyboard is but in text.
    ...glyphColorCommands.map(({ id, digit }) => ({
      id: `global.${id}`,
      preventDefault: true,
      when: (ctx: KeyContext) => !isTyping(ctx),
      match: (event: NormalizedKeyboardEvent) =>
        matchChord(event, {
          key: digit,
          ctrlKey: true,
          metaKey: false,
          shiftKey: false,
          altKey: false,
        }),
      run: async () => {
        await runCommand(id);
        return true;
      },
    })),
    ...(["left", "center-h", "right", "top", "center-v", "bottom"] as const).map((alignment) => ({
      id: `global.align.${alignment}`,
      preventDefault: true,
      when: (ctx: KeyContext) => !isTyping(ctx),
      match: (event: NormalizedKeyboardEvent) =>
        matchChord(event, sidebarShortcuts[`align.${alignment}`]),
      run: (ctx: KeyContext) => alignSelection(ctx.editor, alignment),
    })),
    ...(["union", "intersect", "subtract"] as const).map((operation) => ({
      id: `global.boolean.${operation}`,
      preventDefault: true,
      when: (ctx: KeyContext) => !isTyping(ctx),
      match: (event: NormalizedKeyboardEvent) =>
        matchChord(event, sidebarShortcuts[`boolean.${operation}`]),
      run: (ctx: KeyContext) => applyBooleanSelection(ctx.editor, operation),
    })),
    ...(["horizontal", "vertical"] as const).map((axis) => ({
      id: `global.flip.${axis}`,
      preventDefault: true,
      when: (ctx: KeyContext) => !isTyping(ctx),
      match: (event: NormalizedKeyboardEvent) =>
        matchChord(event, sidebarShortcuts[`flip.${axis}`]),
      run: (ctx: KeyContext) => flipSelection(ctx.editor, axis),
    })),
    {
      id: "global.copy",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          key: "c",
          primaryModifier: true,
          shiftKey: false,
          altKey: false,
        }),
      run: (ctx) => ctx.editor.copy(),
    },
    {
      id: "global.cut",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          key: "x",
          primaryModifier: true,
          shiftKey: false,
          altKey: false,
        }),
      run: (ctx) => ctx.editor.cut(),
    },
    {
      id: "global.paste",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          key: "v",
          primaryModifier: true,
          shiftKey: false,
          altKey: false,
        }),
      run: (ctx) => ctx.editor.paste(ctx.drawingShown),
    },
    {
      id: "global.undo",
      preventDefault: true,
      match: (event) => matchChord(event, { key: "z", primaryModifier: true, shiftKey: false }),
      run: async (ctx) => {
        await ctx.editor.undo();
        return true;
      },
    },
    {
      id: "global.redo",
      preventDefault: true,
      match: (event) => matchChord(event, { key: "z", primaryModifier: true, shiftKey: true }),
      run: async (ctx) => {
        await ctx.editor.redo();
        return true;
      },
    },
    {
      id: "global.zoomIn",
      preventDefault: true,
      match: (event) =>
        event.primaryModifier &&
        !event.shiftKey &&
        !event.altKey &&
        (event.code === "Equal" || event.code === "NumpadAdd"),
      run: (ctx) => {
        ctx.editor.zoomIn();
        return true;
      },
    },
    {
      id: "global.zoomOut",
      preventDefault: true,
      match: (event) =>
        event.primaryModifier &&
        !event.shiftKey &&
        !event.altKey &&
        (event.code === "Minus" || event.code === "NumpadSubtract"),
      run: (ctx) => {
        ctx.editor.zoomOut();
        return true;
      },
    },
    {
      id: "global.zoomToFit",
      preventDefault: true,
      match: (event) =>
        event.shiftKey && !event.primaryModifier && !event.altKey && event.code === "Digit1",
      run: (ctx) => {
        ctx.editor.zoomToFit();
        return true;
      },
    },
    {
      id: "global.zoomToSelection",
      preventDefault: true,
      match: (event) =>
        event.shiftKey && !event.primaryModifier && !event.altKey && event.code === "Digit2",
      run: (ctx) => {
        ctx.editor.zoomToSelection();
        return true;
      },
    },
    {
      id: "global.zoomToActualSize",
      preventDefault: true,
      match: (event) =>
        event.shiftKey && !event.primaryModifier && !event.altKey && event.code === "Digit0",
      run: (ctx) => {
        ctx.editor.setZoom(1);
        return true;
      },
    },
  ];
}

export function createTextKeyDownBindings(): KeyBinding[] {
  // Text input is handled by the hidden textarea (HiddenTextInput component).
  // No keybindings needed — the textarea handles IME, clipboard, and character input.
  return [];
}

export function createCanvasKeyDownBindings(handlers: KeymapHandlers): KeyBinding[] {
  return [
    {
      id: "canvas.temporaryHand.activate",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          code: "Space",
          shiftKey: false,
          altKey: false,
          metaKey: false,
          ctrlKey: false,
        }),
      run: handlers.activateTemporaryHand,
    },
    {
      id: "canvas.toolShortcut",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event, ctx) => {
        if (event.primaryModifier || event.shiftKey || event.altKey) return false;
        return ctx.editor
          .getToolShortcuts()
          .some(
            (entry) => entry.shortcut === event.key || entry.shortcut === event.key.toLowerCase(),
          );
      },
      run: (ctx, e) => {
        const event = normalizeKeyboardEvent(e);
        const shortcut = ctx.editor
          .getToolShortcuts()
          .find(
            (entry) => entry.shortcut === event.key || entry.shortcut === event.key.toLowerCase(),
          );
        if (!shortcut) return false;
        if (shortcut.onSelect) shortcut.onSelect();
        ctx.editor.setActiveTool(shortcut.toolId);
        return true;
      },
    },
    {
      id: "canvas.toggleGrid",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          ...commandShortcuts["view.toggleGrid"],
          metaKey: false,
          ctrlKey: false,
        }),
      run: (ctx) => {
        ctx.editor.grid.toggleVisible();
        return true;
      },
    },
    {
      id: "canvas.toggleSnapToGrid",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) =>
        matchChord(event, {
          ...commandShortcuts["view.toggleSnapToGrid"],
          metaKey: false,
          ctrlKey: false,
        }),
      run: (ctx) => {
        ctx.editor.grid.toggleSnap();
        return true;
      },
    },
    {
      id: "canvas.deleteSelection",
      preventDefault: true,
      when: (ctx) => !isTyping(ctx),
      match: (event) => event.key === "Delete" || event.key === "Backspace",
      run: (ctx, event) => ctx.editor.deleteSelection(event.shiftKey ? "gap" : "fit"),
    },
    {
      id: "canvas.selectAll",
      preventDefault: true,
      match: (event) => matchChord(event, { key: "a", primaryModifier: true }),
      run: (ctx) => {
        ctx.editor.selectAll();
        return true;
      },
    },
  ];
}

export function createCanvasFallbackKeyDownBindings(): KeyBinding[] {
  return [
    {
      id: "canvas.collapseEditingSources",
      match: (event) => matchChord(event, { key: "Escape" }),
      run: (ctx) => ctx.editor.collapseEditingSources(),
    },
  ];
}

export function createGlobalKeyUpBindings(handlers: KeymapHandlers): KeyBinding[] {
  return [
    {
      id: "global.temporaryHand.release",
      preventDefault: true,
      match: (event) => matchChord(event, { code: "Space" }),
      run: handlers.releaseTemporaryHand,
    },
  ];
}

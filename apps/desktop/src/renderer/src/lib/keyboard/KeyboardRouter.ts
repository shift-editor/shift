import {
  createCanvasFallbackKeyDownBindings,
  createCanvasKeyDownBindings,
  createGlobalKeyDownBindings,
  createGlobalKeyUpBindings,
  createTextKeyDownBindings,
} from "./keymaps";
import { normalizeKeyboardEvent } from "./normalize";
import type { KeyboardCommandHandler, KeyBinding, KeyContext } from "./types";

function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== "object") return false;
  const element = target as {
    isContentEditable?: boolean;
    tagName?: string;
    closest?: (selector: string) => unknown;
  };
  if (element.isContentEditable === true) return true;
  if (element.closest?.('[role="dialog"], [aria-modal="true"]')) return true;
  const tag = (element.tagName ?? "").toUpperCase();
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  return !!element.closest?.('[contenteditable="true"], input, textarea, select');
}

export class KeyboardRouter {
  #getContext: () => KeyContext;
  #globalKeyDown: KeyBinding[];
  #textKeyDown: KeyBinding[];
  #canvasKeyDown: KeyBinding[];
  #canvasFallbackKeyDown: KeyBinding[];
  #globalKeyUp: KeyBinding[];
  #temporaryHandActive = false;
  #disposed = false;

  constructor(getContext: () => KeyContext, runCommand: KeyboardCommandHandler) {
    this.#getContext = getContext;
    const handlers = {
      activateTemporaryHand: (ctx: KeyContext) => this.#activateTemporaryHand(ctx),
      releaseTemporaryHand: (ctx: KeyContext) => this.#releaseTemporaryHand(ctx),
    };
    this.#globalKeyDown = createGlobalKeyDownBindings(runCommand);
    this.#textKeyDown = createTextKeyDownBindings();
    this.#canvasKeyDown = createCanvasKeyDownBindings(handlers);
    this.#canvasFallbackKeyDown = createCanvasFallbackKeyDownBindings();
    this.#globalKeyUp = createGlobalKeyUpBindings(handlers);
  }

  /**
   * Retires the router with the view that owns it. Keys are no longer handled, and
   * `drawingShown` answers false in every context already handed out, so a paste still
   * reading the clipboard cannot reach a drawing the view no longer shows.
   */
  dispose(): void {
    this.#disposed = true;
  }

  #context(): KeyContext {
    const ctx = this.#getContext();
    return { ...ctx, drawingShown: () => !this.#disposed && ctx.drawingShown() };
  }

  async handleKeyDown(e: KeyboardEvent): Promise<boolean> {
    if (this.#disposed || isEditableTarget(e.target)) {
      return false;
    }

    const ctx = this.#context();

    // Claimed before the first await: a later preventDefault can miss the
    // native focus move, and on the canvas Tab belongs to the tools.
    if (e.key === "Tab" && ctx.canvasActive) e.preventDefault();

    if (await this.#runBindings(this.#globalKeyDown, ctx, e)) {
      return true;
    }

    if (!ctx.canvasActive) {
      return false;
    }

    if (await this.#runBindings(this.#textKeyDown, ctx, e)) {
      return true;
    }

    if (await this.#runBindings(this.#canvasKeyDown, ctx, e)) {
      return true;
    }

    if (ctx.toolManager.handleKeyDown(e)) {
      // A key the tool used must not also act natively, such as Tab moving focus.
      e.preventDefault();
      return true;
    }

    return this.#runBindings(this.#canvasFallbackKeyDown, ctx, e);
  }

  async handleKeyUp(e: KeyboardEvent): Promise<boolean> {
    if (this.#disposed || isEditableTarget(e.target)) {
      return false;
    }

    const ctx = this.#context();

    if (await this.#runBindings(this.#globalKeyUp, ctx, e)) {
      return true;
    }

    if (!ctx.canvasActive) {
      return false;
    }

    return ctx.toolManager.handleKeyUp(e);
  }

  async #runBindings(
    bindings: readonly KeyBinding[],
    ctx: KeyContext,
    e: KeyboardEvent,
  ): Promise<boolean> {
    const event = normalizeKeyboardEvent(e);

    for (const binding of bindings) {
      if (binding.when && !binding.when(ctx)) continue;
      if (!binding.match(event, ctx)) continue;

      if (binding.preventDefault) {
        e.preventDefault();
      }

      const handled = await binding.run(ctx, e);
      if (handled) return true;
    }

    return false;
  }

  #activateTemporaryHand(ctx: KeyContext): boolean {
    if (this.#temporaryHandActive) {
      return true;
    }

    this.#temporaryHandActive = true;
    ctx.editor.requestTemporaryTool("hand", {});
    return true;
  }

  #releaseTemporaryHand(ctx: KeyContext): boolean {
    if (!this.#temporaryHandActive) {
      return false;
    }

    ctx.editor.returnFromTemporaryTool();
    this.#temporaryHandActive = false;
    return true;
  }
}

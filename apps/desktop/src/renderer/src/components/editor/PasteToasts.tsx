import { useEffect, type ReactNode } from "react";
import { effect } from "@shift/editor/signals";
import { ToastProvider, ToastRoot, ToastTitle, ToastViewport, useToastManager } from "@shift/ui";
import { useEditor } from "@/workspace/WorkspaceContext";
import { pasteNoticeMessage } from "./pasteNoticeMessage";

/** How long a paste notice stays up. */
const TOAST_TIMEOUT_MS = 4000;

/**
 * Gives the editor somewhere to say why a paste did nothing, or what it left
 * out, whether it came from the menu, the shortcut or a command.
 */
export const PasteToasts = ({ children }: { readonly children: ReactNode }) => (
  <ToastProvider timeout={TOAST_TIMEOUT_MS}>
    {children}
    <ToastViewport className="top-auto bottom-12">
      <PasteToastList />
    </ToastViewport>
  </ToastProvider>
);

const PasteToastList = () => {
  const { toasts, add } = useToastManager();
  const editor = useEditor();

  useEffect(() => {
    // The first run reads the notice from before this editor showed, which is old news.
    const announced = editor.pasteNoticeCell.peek();
    const subscription = effect(() => {
      const notice = editor.pasteNoticeCell.value;
      if (!notice || notice === announced) return;

      add({ title: pasteNoticeMessage(notice.kind) });
    });
    return () => subscription.dispose();
  }, [editor, add]);

  return toasts.map((toast) => (
    <ToastRoot key={toast.id} toast={toast}>
      <ToastTitle>{String(toast.title)}</ToastTitle>
    </ToastRoot>
  ));
};

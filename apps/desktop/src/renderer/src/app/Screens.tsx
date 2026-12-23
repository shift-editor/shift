import { useEffect } from "react";
import { Navigate, Outlet, Route, Routes, useLocation } from "react-router";

import { Landing } from "@/views/Landing";
import { Home } from "@/views/Home";
import { Editor } from "@/views/Editor";
import { useSignalState } from "@shift/editor/signals";
import { useEditor, useFont, useFontSession } from "@/workspace/WorkspaceContext";
import { FontSessionProvider } from "@/workspace/FontSessionProvider";
import { DebugProvider } from "@/context/DebugProvider";
import { SettingsNavigationProvider } from "@/context/SettingsNavigationProvider";
import { GlyphCatalogProvider, HeldGlyphCatalog } from "@/context/GlyphCatalogProvider";
import { PasteToasts } from "@/components/editor/PasteToasts";
import { PreviewNoticeProvider } from "@/context/PreviewNoticeProvider";
import { useDocumentViewMemory } from "@/hooks/useDocumentViewMemory";
import { AboutScreen } from "@/views/AboutScreen";
import { FeedbackScreen } from "@/views/FeedbackScreen";
import { ExportProvider } from "@/context/ExportProvider";
import { DocumentErrorBoundary } from "./DocumentErrorBoundary";

declare const __PLAYWRIGHT__: boolean;

/**
 * Routes launcher, About, Feedback, and workspace windows to their screen trees.
 *
 * @remarks
 * Main chooses the initial route when it creates a window. Launcher, About and
 * Feedback routes do not connect to a workspace; workspace routes connect through the
 * sender window and fail if main has not attached that window to a session.
 */
export const Screens = () => {
  return (
    <Routes>
      <Route path="/about" element={<AboutScreen />} />
      <Route path="/feedback" element={<FeedbackScreen />} />
      <Route path="/launcher" element={<Landing />} />
      <Route path="/e2e-root-render-failure" element={<E2ERootRenderFailure />} />
      <Route
        element={
          <FontSessionProvider>
            <DocumentErrorBoundary>
              <DebugProvider>
                <FontSessionScreens />
              </DebugProvider>
            </DocumentErrorBoundary>
          </FontSessionProvider>
        }
      >
        <Route path="/home" />
        <Route path="/editor/:glyphId" element={<Editor />} />
        <Route path="/canvas" element={<Editor />} />
        <Route path="/e2e-document-render-failure" element={<E2EDocumentRenderFailure />} />
      </Route>
      <Route path="*" element={<Navigate to="/launcher" replace />} />
    </Routes>
  );
};

const FontSessionScreens = () => {
  const location = useLocation();
  useDocumentViewMemory();

  // Preserve the resident catalog atlas across screen navigation. Route visibility
  // must not own the WebGPU device or trigger another complete atlas upload.
  const catalogActive = location.pathname === "/home";

  return (
    <GlyphCatalogProvider>
      <PreviewNoticeProvider>
        <ExportProvider>
          <SettingsNavigationProvider>
            <ShiftSessionSetup />
            {/* One consumer for the whole font window, so a paste says why it did nothing on every screen. */}
            <PasteToasts>
              <div
                aria-hidden={!catalogActive}
                className={catalogActive ? undefined : "pointer-events-none fixed inset-0 z-0"}
                inert={!catalogActive}
              >
                <HeldGlyphCatalog held={!catalogActive}>
                  <Home />
                </HeldGlyphCatalog>
              </div>
              <div className={catalogActive ? undefined : "relative z-10"}>
                <Outlet />
              </div>
            </PasteToasts>
          </SettingsNavigationProvider>
        </ExportProvider>
      </PreviewNoticeProvider>
    </GlyphCatalogProvider>
  );
};

const E2ERootRenderFailure = () => {
  if (__PLAYWRIGHT__) throw new Error("E2E root render failure");
  return <Navigate to="/launcher" replace />;
};

const E2EDocumentRenderFailure = () => {
  if (__PLAYWRIGHT__) throw new Error("E2E document render failure");
  return <Navigate to="/home" replace />;
};

const ShiftSessionSetup = () => {
  const session = useFontSession();
  const font = useFont();
  const editor = useEditor();
  const documentLoaded = useSignalState(font.loadedCell);

  useEffect(() => {
    if (!documentLoaded) return;

    editor.setExternalLocation(font.defaultLocation());
    if (session.mode === "workspace") editor.selectSource(font.defaultSource.id);
  }, [documentLoaded, editor, font, session.mode]);

  return null;
};

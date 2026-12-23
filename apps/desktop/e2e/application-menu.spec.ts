import fs from "node:fs";
import type { Page } from "@playwright/test";
import {
  documentTest as launcherTest,
  documentWorkspaceTest as authoredTest,
  expect,
  FONTS,
  waitForWorkspaceReady,
} from "./fixtures/electronApp";
import {
  applicationMenuItemEnabled,
  applicationMenuSummary,
  clickApplicationMenuItem,
  clipboardText,
  convertPreview,
  openFontFromLauncher,
  sessionMode,
  writeClipboardHtml,
  writeClipboardText,
} from "./fixtures/documentLifecycle";
import { glyphSearch, openFontInfo } from "./fixtures/appLocators";
import { EditorDriver } from "./fixtures/EditorDriver";
import { selectedComponentHitPoint } from "./fixtures/editorInteractions";
import { openCubicPointTypes, openScratchGlyph, WAVE_CONTOUR } from "./fixtures/scratchGlyph";

const binaryPreviewTest = launcherTest.extend({
  openFontPath: FONTS.mutatorSansTtf,
});
const convertiblePreviewTest = launcherTest.extend({
  openFontPath: FONTS.mutatorSansLightCondensed,
});

async function expectCloseOnlyWindowControls(page: Page): Promise<void> {
  const windowControls = page.getByRole("toolbar", { name: "Window controls" });

  if (process.platform !== "darwin") {
    await expect(windowControls).toHaveCount(0);
    return;
  }

  await expect(windowControls.getByRole("button", { name: "close" })).toBeVisible();
  await expect(windowControls.getByRole("button", { name: "minimize" })).toHaveCount(0);
  await expect(windowControls.getByRole("button", { name: "maximize" })).toHaveCount(0);
}

launcherTest(
  "application menu exposes native shell actions",
  { tag: "@os" },
  async ({ electronApp, page }) => {
    await expect
      .poll(() => applicationMenuItemEnabled(page, electronApp, "window.close"))
      .toBe(true);

    // Item identities, labels, and accelerators are unit-tested in menuItems.test.ts; this
    // test owns the platform-specific native roles and menu placement.
    const menu = await applicationMenuSummary(electronApp);

    if (menu.platform === "darwin") {
      expect(menu.topLevelLabels).toContain("Window");
      expect(menu.topLevelRoles).toContain("windowmenu");
      expect(menu.roles).toEqual(
        expect.arrayContaining([
          "services",
          "hide",
          "hideothers",
          "unhide",
          "minimize",
          "zoom",
          "front",
        ]),
      );
    } else {
      expect(menu.roles).toContain("quit");
    }

    expect(menu.settingsInstalled).toBe(true);
    expect(menu.fileIds).not.toContain("app.showSettings");
    expect(menu.fileIds).toEqual(expect.arrayContaining(["tab.close", "window.close"]));
    expect(menu.editIds.includes("app.showSettings")).toBe(menu.platform !== "darwin");
    expect(menu.glyphIds).toContain("glyph.addComponent");
    expect(menu.addComponentAccelerator).toBe("CmdOrCtrl+Shift+C");
    expect(menu.viewLabels.includes("Developer")).toBe(
      !menu.packaged && menu.platform === "darwin",
    );
  },
);

launcherTest(
  "About uses platform-appropriate window controls",
  { tag: "@os" },
  async ({ electronApp, page }) => {
    const aboutOpened = electronApp.waitForEvent("window");

    await clickApplicationMenuItem(page, electronApp, "app.showAbout");
    const aboutPage = await aboutOpened;
    await aboutPage.waitForURL(/#\/about\?/);

    await expectCloseOnlyWindowControls(aboutPage);

    const aboutWindow = await electronApp.browserWindow(aboutPage);
    expect(await aboutWindow.evaluate((window) => window.isModal())).toBe(false);
    await aboutWindow.dispose();
  },
);

const simulatedUpdateTest = launcherTest.extend({ simulatedUpdate: true });

simulatedUpdateTest(
  "An update is offered, downloaded and put off in the update strip",
  async ({ page }) => {
    const strip = page.getByRole("status", { name: /9\.9\.9 update$/ });

    await expect(strip.getByText("Update available")).toBeVisible({ timeout: 15_000 });
    await strip.getByRole("button", { name: "Download" }).click();
    await expect(strip.getByText("Downloaded")).toBeVisible({ timeout: 15_000 });
    await expect(strip.getByRole("button", { name: "Restart" })).toBeVisible();

    await strip.getByRole("button", { name: "Later" }).click();
    await expect(strip).toBeHidden();
  },
);

const simulatedWorkspaceUpdateTest = authoredTest.extend({ simulatedUpdate: true });

simulatedWorkspaceUpdateTest(
  "The update strip sits above the glyph canvas",
  async ({ editor, page }) => {
    await editor.openGlyphByName("A");
    const strip = page.getByRole("status", { name: /9\.9\.9 update$/ });

    await expect(strip.getByText("Update available")).toBeVisible({ timeout: 15_000 });
    // A click lands only on the topmost element, so this fails while the canvas covers the strip.
    await strip.getByRole("button", { name: "Download" }).click();
    await expect(strip.getByText("Downloaded")).toBeVisible({ timeout: 15_000 });
  },
);

launcherTest("Feedback opens a modeless composer", async ({ electronApp, page }) => {
  const feedbackOpened = electronApp.waitForEvent("window");

  await clickApplicationMenuItem(page, electronApp, "help.emailFeedback");
  const feedbackPage = await feedbackOpened;
  await feedbackPage.waitForURL(/#\/feedback$/);

  const feedback = feedbackPage.getByRole("textbox", { name: "Email message" });
  const sendFeedback = feedbackPage.getByRole("button", { name: "Send Feedback" });
  await expect(feedbackPage.getByRole("heading", { name: "Feedback" })).toBeVisible();
  await expect(sendFeedback).toBeDisabled();
  await expect(feedbackPage.getByRole("button", { name: "Cancel" })).toBeVisible();
  await expect(feedbackPage.getByRole("link", { name: "open an issue on GitHub" })).toHaveAttribute(
    "href",
    "https://github.com/shift-editor/shift/issues/new?template=bug_report.yml",
  );
  await expect(feedbackPage.getByRole("link", { name: "Discord" })).toHaveAttribute(
    "href",
    "https://discord.gg/tgcy4R3Va4",
  );

  await feedback.fill("   ");
  await expect(sendFeedback).toBeDisabled();
  await feedback.fill("The editor is working well.");
  await expect(sendFeedback).toBeEnabled();
  await expect(sendFeedback).toHaveAttribute("aria-keyshortcuts", "Meta+Enter Control+Enter");

  await feedback.press(process.platform === "darwin" ? "Meta+A" : "Control+A");
  expect(
    await feedback.evaluate((textarea: HTMLTextAreaElement) => ({
      start: textarea.selectionStart,
      end: textarea.selectionEnd,
      length: textarea.value.length,
    })),
  ).toEqual({ start: 0, end: 27, length: 27 });

  await expectCloseOnlyWindowControls(feedbackPage);

  const feedbackWindow = await electronApp.browserWindow(feedbackPage);
  expect(await feedbackWindow.evaluate((window) => window.isModal())).toBe(false);
  await feedbackWindow.dispose();
});

authoredTest("Settings opens the active font configuration", async ({ electronApp, page }) => {
  await clickApplicationMenuItem(page, electronApp, "app.showSettings");

  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Font", exact: true })).toBeVisible();
});

authoredTest(
  "Add Component picks, selects, deletes, and restores a glyph reference",
  async ({ editor, page }) => {
    await editor.openGlyphByName("A");

    // B has contours of its own and does not place A, so A can take it as a component.
    const candidate = { name: "B", initialCount: (await editor.components()).length };

    await editor.press(process.platform === "darwin" ? "Meta+Shift+C" : "Control+Shift+C");
    const picker = page.getByRole("dialog", { name: "Add Component" });
    await expect(picker).toBeVisible();
    const search = picker.getByRole("combobox", { name: "Search components" });
    await search.fill(candidate.name);
    await expect(
      picker.getByRole("option", { name: `Add ${candidate.name} as a component` }),
    ).toBeVisible();
    await search.press("Enter");

    await expect(picker).not.toBeVisible();
    await expect
      .poll(async () => (await editor.components()).length)
      .toBe(candidate.initialCount + 1);
    // The new component is selected, and it is the candidate glyph.
    await expect(async () => {
      const [selectedId] = await editor.selectionIds();
      expect(await editor.components()).toContainEqual(
        expect.objectContaining({ id: selectedId, baseGlyphName: candidate.name }),
      );
    }).toPass();

    const [componentId] = await editor.selectionIds();
    const contextTarget = { componentId, ...(await selectedComponentHitPoint(page)) };
    await editor.press("Escape");
    await expect.poll(() => editor.selectionIds()).toEqual([]);
    await page.mouse.click(contextTarget.x, contextTarget.y, { button: "right" });
    await expect.poll(() => editor.selectionIds()).toEqual([contextTarget.componentId]);

    const contextMenuDelete = page.getByRole("menuitem", { name: "Delete", exact: true });
    await expect(contextMenuDelete).toBeVisible();
    await contextMenuDelete.click();
    await expect.poll(async () => (await editor.components()).length).toBe(candidate.initialCount);

    await editor.undo();
    await expect
      .poll(async () => (await editor.components()).length)
      .toBe(candidate.initialCount + 1);
    // The engine restores the layer at once; the component shows in the objects panel,
    // and can be selected, once the workspace confirms the undo and its projection returns.
    const componentRow = page.getByTestId(`object-${contextTarget.componentId}`);
    await expect(componentRow).toBeVisible();
    await page.mouse.click(contextTarget.x, contextTarget.y);
    await expect.poll(() => editor.selectionIds()).toEqual([contextTarget.componentId]);
    await editor.press("Delete");
    await expect.poll(async () => (await editor.components()).length).toBe(candidate.initialCount);

    await editor.undo();
    await expect
      .poll(async () => (await editor.components()).length)
      .toBe(candidate.initialCount + 1);

    await expect(componentRow).toBeVisible();
    await editor.press("Escape");
    await expect.poll(() => editor.selectionIds()).toEqual([]);
    await componentRow.click({ button: "right" });
    await expect.poll(() => editor.selectionIds()).toEqual([contextTarget.componentId]);
    await expect(contextMenuDelete).toBeVisible();
    await contextMenuDelete.click();
    await expect.poll(async () => (await editor.components()).length).toBe(candidate.initialCount);

    await editor.undo();
    await expect
      .poll(async () => (await editor.components()).length)
      .toBe(candidate.initialCount + 1);

    await componentRow.click();
    await componentRow.press("Backspace");
    await expect.poll(async () => (await editor.components()).length).toBe(candidate.initialCount);

    await editor.undo();
    await expect
      .poll(async () => (await editor.components()).length)
      .toBe(candidate.initialCount + 1);
  },
);

authoredTest(
  "Add Component creates a missing glyph after confirmation",
  async ({ electronApp, editor, page }) => {
    await editor.openGlyphByName("A");

    const glyphs = new Set((await editor.glyphNames()).map((name) => name.toLowerCase()));
    const name = ["aacute", "arrowleft", "Omega"].find((name) => !glyphs.has(name.toLowerCase()));
    if (!name) throw new Error("Expected a glyph name the font lacks");
    const candidate = { name, initialCount: (await editor.components()).length };

    await clickApplicationMenuItem(page, electronApp, "glyph.addComponent");
    const picker = page.getByRole("dialog", { name: "Add Component" });
    const search = picker.getByRole("combobox", { name: "Search components" });
    await search.fill(candidate.name);
    await expect
      .poll(() =>
        picker
          .getByRole("option")
          .evaluateAll((options) => options.map((option) => option.getAttribute("aria-label"))),
      )
      .toContain(`Create and add ${candidate.name} as a component`);
    await search.press("Enter");

    const confirmation = page.getByRole("dialog", { name: `Create ${candidate.name}?` });
    await expect(confirmation).toBeVisible();
    await confirmation.getByRole("button", { name: "Create", exact: true }).click();

    await expect(async () => {
      const components = await editor.components();
      expect(components).toHaveLength(candidate.initialCount + 1);
      expect(components).toContainEqual(expect.objectContaining({ baseGlyphName: candidate.name }));
    }).toPass();

    await clickApplicationMenuItem(page, electronApp, "edit.undo");
    await expect
      .poll(async () => ({
        componentCount: (await editor.components()).length,
        glyphExists: (await editor.glyphNames()).includes(candidate.name),
      }))
      .toEqual({ componentCount: candidate.initialCount, glyphExists: false });
  },
);

authoredTest(
  "Settings rounds mapping display without losing editing precision",
  async ({ editor, page }) => {
    await openFontInfo(page);
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "Axes", exact: true }).click();
    await settings.getByRole("button", { name: "Create axis", exact: true }).click();
    await page.getByRole("menuitem", { name: "Add custom axis" }).click();
    await settings.getByRole("tab", { name: "Mapping", exact: true }).click();

    const input = settings.getByLabel("Source mapping point 2", { exact: true });
    await input.focus();
    await expect(input).toBeFocused();
    await input.fill("42.85278");
    await expect(input).toHaveValue("42.85278");
    await settings.getByRole("heading", { name: "Source Mapping" }).click();
    await expect(input).toHaveValue("42.85");

    await expect
      .poll(async () =>
        (await editor.fontOverview()).axisMappings.flatMap((mapping) =>
          mapping.points.flatMap((point) => Object.values(point.output.values)),
        ),
      )
      .toContain(42.85278);

    const { axisMappings } = await editor.fontOverview();
    await input.focus();
    await expect(input).toHaveValue("42.85278");
    await settings.getByRole("heading", { name: "Source Mapping" }).click();
    await expect(input).toHaveValue("42.85");
    expect((await editor.fontOverview()).axisMappings).toEqual(axisMappings);
  },
);

authoredTest(
  "Mapping graph keeps a crossed-point drag as one undoable edit",
  async ({ editor, electronApp, page }) => {
    await openFontInfo(page);
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("button", { name: "Axes", exact: true }).click();
    await settings.getByRole("button", { name: "Create axis", exact: true }).click();
    await page.getByRole("menuitem", { name: "Add custom axis" }).click();
    await settings.getByRole("tab", { name: "Mapping", exact: true }).click();
    await settings.getByRole("button", { name: "Add point", exact: true }).click();
    await settings.getByRole("button", { name: "Add point", exact: true }).click();

    const graph = settings.getByRole("img", {
      name: "Custom Axis external to source mapping",
    });
    const handle = graph.getByTestId("mapping-point-2");
    await expect(handle).toBeVisible();
    expect(await graph.locator("text").allTextContents()).toEqual([
      "0",
      "20",
      "40",
      "60",
      "80",
      "100",
      "0",
      "20",
      "40",
      "60",
      "80",
      "100",
    ]);

    const mappingCoordinates = async (): Promise<readonly [number, number][]> => {
      const [mapping] = (await editor.fontOverview()).axisMappings;
      const axisId = mapping?.inputs[0];
      if (!mapping || !axisId) throw new Error("Expected an independent axis mapping");

      return mapping.points.map((point) => [
        point.input.values[axisId]!,
        point.output.values[axisId]!,
      ]);
    };
    const centerOf = async (testId: string): Promise<{ x: number; y: number }> => {
      const bounds = await graph.getByTestId(testId).boundingBox();
      if (!bounds) throw new Error(`Expected ${testId} to be visible`);

      return { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 };
    };

    const userField = settings.getByLabel("User mapping point 2", { exact: true });
    const sourceField = settings.getByLabel("Source mapping point 2", { exact: true });
    // Click completion does not await the Settings form's workspace save.
    // Capture confirmed coordinates only after both added points are durable.
    await expect.poll(mappingCoordinates).toEqual([
      [0, 0],
      [25, 25],
      [50, 50],
      [100, 100],
    ]);
    const before = await mappingCoordinates();
    const beforeCenter = await centerOf("mapping-point-2");
    const neighborCenter = await centerOf("mapping-point-3");
    const endpointCenter = await centerOf("mapping-point-4");
    await expect(handle).toHaveCSS("cursor", "grab");

    await page.mouse.move(beforeCenter.x, beforeCenter.y);
    await page.mouse.down();
    await expect(handle).toHaveCSS("cursor", "grabbing");
    await expect(graph).toHaveCSS("cursor", "grabbing");

    const crossedX = neighborCenter.x + (endpointCenter.x - neighborCenter.x) * 0.4;
    await page.mouse.move(crossedX, beforeCenter.y - 15, { steps: 3 });
    await expect
      .poll(async () => Number(await userField.inputValue()))
      .toBeGreaterThan(before[2]![0]);
    const firstCrossedUser = Number(await userField.inputValue());
    expect(await mappingCoordinates()).toEqual(before);

    const continuedX = neighborCenter.x + (endpointCenter.x - neighborCenter.x) * 0.65;
    await page.mouse.move(continuedX, beforeCenter.y - 25, { steps: 2 });
    await expect
      .poll(async () => Number(await userField.inputValue()))
      .toBeGreaterThan(firstCrossedUser);
    expect(Number(await sourceField.inputValue())).toBeGreaterThan(before[1]![1]);
    await expect(handle).toHaveCSS("cursor", "grabbing");
    await page.mouse.up();

    await expect.poll(mappingCoordinates).not.toEqual(before);
    const after = await mappingCoordinates();
    const afterCenter = await centerOf("mapping-point-2");
    expect(after[1]![0]).toBeGreaterThan(before[2]![0]);
    expect(Number(await userField.inputValue())).toBeCloseTo(after[1]![0], 2);
    expect(Number(await sourceField.inputValue())).toBeCloseTo(after[1]![1], 2);

    await clickApplicationMenuItem(page, electronApp, "edit.undo");
    await expect.poll(mappingCoordinates).toEqual(before);
    await expect
      .poll(async () => Number(await userField.inputValue()))
      .toBeCloseTo(before[1]![0], 2);
    await expect
      .poll(async () => (await centerOf("mapping-point-2")).x)
      .toBeCloseTo(beforeCenter.x);

    await clickApplicationMenuItem(page, electronApp, "edit.redo");
    await expect.poll(mappingCoordinates).toEqual(after);
    await expect
      .poll(async () => Number(await sourceField.inputValue()))
      .toBeCloseTo(after[1]![1], 2);
    await expect.poll(async () => (await centerOf("mapping-point-2")).x).toBeCloseTo(afterCenter.x);
  },
);

convertiblePreviewTest(
  "View menu distinguishes canvas zoom from interface size",
  async ({ electronApp, page }) => {
    const workspacePage = await openFontFromLauncher(page, electronApp);
    await convertPreview(workspacePage, () =>
      clickApplicationMenuItem(workspacePage, electronApp, "file.save"),
    );
    await waitForWorkspaceReady(workspacePage);

    const browserWindow = await electronApp.browserWindow(workspacePage);
    const originalInterfaceSize = await browserWindow.evaluate((window) =>
      window.webContents.getZoomFactor(),
    );
    const workspace = new EditorDriver(workspacePage, electronApp);
    const originalCanvasZoom = await workspace.zoomLevel();

    await clickApplicationMenuItem(workspacePage, electronApp, "view.zoomIn");
    const canvasZoom = await workspace.zoomLevel();
    expect(canvasZoom).toBeGreaterThan(originalCanvasZoom);
    expect(await browserWindow.evaluate((window) => window.webContents.getZoomFactor())).toBe(
      originalInterfaceSize,
    );

    await clickApplicationMenuItem(workspacePage, electronApp, "ui.increaseSize");
    expect(
      await browserWindow.evaluate((window) => window.webContents.getZoomFactor()),
    ).toBeGreaterThan(originalInterfaceSize);
    expect(await workspace.zoomLevel()).toBe(canvasZoom);
    await browserWindow.dispose();
  },
);

authoredTest(
  "Home focuses one reusable launcher window",
  { tag: "@os" },
  async ({ electronApp, page }) => {
    authoredTest.skip(
      process.platform !== "darwin",
      "Home currently lives in the macOS Window menu",
    );
    const initialWindowCount = electronApp.windows().length;
    const launcherOpened = electronApp.waitForEvent("window");

    await clickApplicationMenuItem(page, electronApp, "window.showHome");
    const launcher = await launcherOpened;
    await launcher.waitForURL(/#\/launcher$/);
    expect(electronApp.windows()).toHaveLength(initialWindowCount + 1);

    await clickApplicationMenuItem(page, electronApp, "window.showHome");
    expect(electronApp.windows()).toHaveLength(initialWindowCount + 1);
    const launcherWindow = await electronApp.browserWindow(launcher);
    await expect.poll(() => launcherWindow.evaluate((window) => window.isFocused())).toBe(true);
    await launcherWindow.dispose();
  },
);

launcherTest(
  "application menu disables document commands on the launcher",
  { tag: "@os" },
  async ({ electronApp, page }) => {
    await expect
      .poll(() => applicationMenuItemEnabled(page, electronApp, "app.showSettings"))
      .toBe(false);
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "file.new")).toBe(true);
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "file.open")).toBe(true);
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "file.save")).toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(page, electronApp, "file.saveAs"))
      .toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(page, electronApp, "file.export"))
      .toBe(false);
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "edit.copy")).toBe(false);
  },
);

binaryPreviewTest(
  "application menu keeps binary previews read-only",
  async ({ electronApp, page }) => {
    const workspacePage = await openFontFromLauncher(page, electronApp);

    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "app.showSettings"))
      .toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.save"))
      .toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.saveAs"))
      .toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.export"))
      .toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "edit.copy"))
      .toBe(false);
  },
);

convertiblePreviewTest(
  "application menu converts a preview and refreshes authored capabilities",
  async ({ electronApp, page, saveShiftPath }) => {
    const workspacePage = await openFontFromLauncher(page, electronApp);

    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.save"))
      .toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.saveAs"))
      .toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.export"))
      .toBe(false);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "edit.copy"))
      .toBe(false);

    await convertPreview(workspacePage, () =>
      clickApplicationMenuItem(workspacePage, electronApp, "file.save"),
    );
    await waitForWorkspaceReady(workspacePage);
    await expect.poll(() => sessionMode(workspacePage, electronApp)).toBe("workspace");
    expect(fs.existsSync(saveShiftPath)).toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "file.export"))
      .toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(workspacePage, electronApp, "edit.copy"))
      .toBe(true);
  },
);

authoredTest(
  "Edit > Paste says once why nothing was pasted, in the grid and in the editor",
  async ({ electronApp, page, editor }) => {
    const message = page.getByText("Can't paste this format. In Figma, use Copy as SVG.");
    await writeClipboardHtml(electronApp, "<b>copied from Figma</b>");

    await clickApplicationMenuItem(page, electronApp, "edit.paste");
    await expect(message).toBeVisible();
    await expect(message).toHaveCount(1);
    // The first toast is gone before the second paste, so the second one is its own.
    await expect(message).toBeHidden({ timeout: 10_000 });

    await editor.openGlyphByName("A");
    await clickApplicationMenuItem(page, electronApp, "edit.paste");
    await expect(message).toBeVisible();
    await expect(message).toHaveCount(1);
  },
);

authoredTest(
  "native Edit menu targets text controls and canvas authoring",
  { tag: "@os" },
  async ({ electronApp, page, editor }) => {
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "file.save")).toBe(true);
    await expect
      .poll(() => applicationMenuItemEnabled(page, electronApp, "file.export"))
      .toBe(true);
    await expect.poll(() => applicationMenuItemEnabled(page, electronApp, "edit.copy")).toBe(true);

    const search = await glyphSearch(page);
    await search.fill("Alpha");
    await search.selectText();
    await clickApplicationMenuItem(page, electronApp, "edit.copy");
    await expect.poll(() => clipboardText(electronApp)).toBe("Alpha");

    await writeClipboardText(electronApp, "Beta");
    await clickApplicationMenuItem(page, electronApp, "edit.paste");
    await expect(search).toHaveValue("Beta");
    await search.fill("");

    await editor.openGlyphByName("A");
    const originalPointCount = await editor.pointCount();
    expect(originalPointCount).toBeGreaterThan(0);

    await clickApplicationMenuItem(page, electronApp, "edit.selectAll");
    await expect.poll(async () => (await editor.selectionIds()).length).toBe(originalPointCount);
    await clickApplicationMenuItem(page, electronApp, "edit.copy");
    await expect.poll(() => clipboardText(electronApp)).not.toBe("");

    await clickApplicationMenuItem(page, electronApp, "edit.paste");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount * 2);

    await clickApplicationMenuItem(page, electronApp, "edit.undo");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount);
    await clickApplicationMenuItem(page, electronApp, "edit.redo");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount * 2);

    await clickApplicationMenuItem(page, electronApp, "edit.deleteSelection");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount);
    await clickApplicationMenuItem(page, electronApp, "edit.undo");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount * 2);

    await clickApplicationMenuItem(page, electronApp, "edit.selectAll");
    await clickApplicationMenuItem(page, electronApp, "edit.cut");
    await expect.poll(() => editor.pointCount()).toBe(0);
    await clickApplicationMenuItem(page, electronApp, "edit.undo");
    await expect.poll(() => editor.pointCount()).toBe(originalPointCount * 2);
  },
);

authoredTest(
  "native Delete uses fitted deletion rather than raw point removal",
  async ({ page, editor, electronApp }) => {
    const { middle } = await openScratchGlyph(editor, "deletionWave", [WAVE_CONTOUR]);
    await expect
      .poll(() => editor.outline())
      .toMatchObject([{ points: openCubicPointTypes(4).map((pointType) => ({ pointType })) }]);
    await editor.clickPoint(middle);

    await clickApplicationMenuItem(page, electronApp, "edit.deleteSelection");

    await expect
      .poll(() => editor.outline())
      .toMatchObject([{ points: openCubicPointTypes(3).map((pointType) => ({ pointType })) }]);
    expect(await editor.outline()).toMatchObject([
      { points: expect.not.arrayContaining([expect.objectContaining({ id: middle })]) },
    ]);
  },
);

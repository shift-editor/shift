import { describe, expect, it } from "vitest";
import type { Outline, OutlineContour } from "@/testing/reads";
import { expectEdit } from "@/testing/expectEdit";
import { useTestEditor, WEIGHT } from "@/testing/fontFixture";

const editor = useTestEditor();

// The documents below are handwritten to follow the shape of what each tool
// exports; they are not copies of real exports.

/** Illustrator's Save As SVG: an XML header and doctype, `id="Layer_1"`, a style sheet, several shapes. */
const ILLUSTRATOR_SVG = `<?xml version="1.0" encoding="utf-8"?>
<!-- Generator: Adobe Illustrator 28.0.0, SVG Export Plug-In . SVG Version: 6.00 Build 0)  -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
  <!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
  <!ENTITY ns_ai "http://ns.adobe.com/AdobeIllustrator/10.0/">
]>
<svg version="1.1" id="Layer_1" xmlns:x="&ns_extend;" xmlns:i="&ns_ai;" xmlns="http://www.w3.org/2000/svg"
	 xmlns:xlink="http://www.w3.org/1999/xlink" x="0px" y="0px" width="100px" height="100px"
	 viewBox="0 0 100 100" style="enable-background:new 0 0 100 100;" xml:space="preserve">
<style type="text/css">
	.st0{fill:#E6332A;}
	.st1{fill:none;stroke:#000000;stroke-miterlimit:10;}
</style>
<rect x="10" y="10" width="30" height="20" class="st0"/>
<polygon class="st0" points="60,10 90,10 90,40 60,40 "/>
<circle class="st1" cx="50" cy="60" r="10"/>
</svg>`;

/** Figma's Copy as SVG: a full-frame clip group, an even-odd frame with a hole, and a defs block. */
const FIGMA_SVG = `<svg width="100" height="100" viewBox="0 0 100 100" fill="none" xmlns="http://www.w3.org/2000/svg">
<g clip-path="url(#clip0_1_2)">
<path fill-rule="evenodd" clip-rule="evenodd" d="M10 10H90V90H10V10ZM30 30H70V70H30V30Z" fill="#D9D9D9"/>
</g>
<defs>
<clipPath id="clip0_1_2">
<rect width="100" height="100" fill="white"/>
</clipPath>
</defs>
</svg>`;

const SQUARE_SVG = '<svg><rect width="10" height="10"/></svg>';

/** The contours' extent, left, bottom, right, top; fine for shapes whose extremes are points. */
function extent(outline: Outline): readonly [number, number, number, number] {
  const points = outline.flatMap((contour) => contour.points);
  const xs = points.map((point) => point.x);
  const ys = points.map((point) => point.y);
  return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
}

/** Positive when the contour runs counter-clockwise, y up. */
function area(contour: OutlineContour): number {
  const { points } = contour;
  return (
    points.reduce((sum, point, index) => {
      const next = points[(index + 1) % points.length]!;
      return sum + (point.x * next.y - next.x * point.y);
    }, 0) / 2
  );
}

describe("pasting SVG from another app", () => {
  it("pastes an Illustrator document: every shape, fitted to the em, with its bottom-left at the origin", async () => {
    editor.copyFromAnotherApp({ text: ILLUSTRATOR_SVG });

    await expectEdit(
      editor,
      (e) => e.paste(),
      async (e) => {
        const outline = await e.outline();

        expect(outline).toHaveLength(3);
        // The artwork spans 80 by 60: 10..90 across, 10..70 down.
        expect(extent(outline)).toEqual([0, 0, 1000, 750]);
        expect(e.pasteNotice()).toBeNull();
      },
    );
  });

  it("pastes a Figma document with a clip frame and an even-odd hole", async () => {
    editor.copyFromAnotherApp({ text: FIGMA_SVG });

    await expectEdit(
      editor,
      (e) => e.paste(),
      async (e) => {
        const outline = await e.outline();

        expect(outline).toHaveLength(2);
        expect(extent(outline)).toEqual([0, 0, 1000, 1000]);
        const [frame, hole] = outline as [OutlineContour, OutlineContour];
        expect(Math.sign(area(hole))).toBe(-Math.sign(area(frame)));
      },
    );
  });

  it("flips y so what was at the top of the artwork is the highest point", async () => {
    editor.copyFromAnotherApp({ text: '<svg><path d="M0,10 L10,10 L5,0 Z"/></svg>' });

    await editor.paste();

    const [contour] = await editor.outline();
    // The apex points up on screen, so it is the highest point once y runs up.
    expect(contour!.points.map(({ x, y }) => [x, y])).toEqual([
      [0, 0],
      [1000, 0],
      [500, 1000],
    ]);
  });

  it("keeps bare path data in font units, y up, unscaled", async () => {
    editor.copyFromAnotherApp({ text: "M0,0 L100,0 L100,50 Z" });

    expect(await editor.paste()).toBe(true);

    const [contour] = await editor.outline();
    expect(contour!.points.map(({ x, y }) => [x, y])).toEqual([
      [0, 0],
      [100, 0],
      [100, 50],
    ]);
  });

  it("lands the first paste exactly where the artwork says, then steps by the offset", async () => {
    editor.copyFromAnotherApp({ text: SQUARE_SVG });

    await editor.paste();
    await editor.paste();
    await editor.paste();

    const [first, second, third] = (await editor.outline()).map((contour) => extent([contour]));
    expect(first).toEqual([0, 0, 1000, 1000]);
    expect(second).toEqual([20, -20, 1020, 980]);
    expect(third).toEqual([40, -40, 1040, 960]);
  });

  it("puts two pastes made at once on different offsets", async () => {
    editor.copyFromAnotherApp({ text: SQUARE_SVG });

    const results = await Promise.all([editor.paste(), editor.paste()]);

    expect(results).toEqual([true, true]);
    const [first, second] = (await editor.outline()).map((contour) => extent([contour]));
    expect(first).toEqual([0, 0, 1000, 1000]);
    expect(second).toEqual([20, -20, 1020, 980]);
  });

  it("steps from the start again for newly copied content", async () => {
    editor.copyFromAnotherApp({ text: SQUARE_SVG });
    await editor.paste();
    await editor.paste();

    editor.copyFromAnotherApp({ text: '<svg><rect width="20" height="20"/></svg>' });
    await editor.paste();

    const outline = await editor.outline();
    expect(extent([outline[2]!])).toEqual([0, 0, 1000, 1000]);
  });

  it("does not step the offset for a paste that failed", async () => {
    editor.copyFromAnotherApp({ text: "<svg><path d='M0,0 L'" });
    expect(await editor.paste()).toBe(false);

    editor.copyFromAnotherApp({ text: SQUARE_SVG });
    await editor.paste();

    expect(extent(await editor.outline())).toEqual([0, 0, 1000, 1000]);
  });

  it("removes the whole paste with one undo", async () => {
    editor.copyFromAnotherApp({ text: ILLUSTRATOR_SVG });
    await editor.paste();
    expect(await editor.outline()).toHaveLength(3);

    await editor.undo();

    expect(await editor.outline()).toEqual([]);
  });

  it("selects what it pastes", async () => {
    editor.copyFromAnotherApp({ text: ILLUSTRATOR_SVG });

    await editor.paste();

    const outline = await editor.outline();
    expect(editor.selectionIds()).toEqual(
      outline.flatMap((contour) => contour.points.map((p) => p.id)),
    );
  });
});

describe("pasting what cannot be used", () => {
  it("says to use Copy as SVG when the clipboard offers HTML and no plain text", async () => {
    editor.copyFromAnotherApp({ html: true });

    expect(await editor.paste()).toBe(false);

    expect(editor.pasteNotice()).toBe("html-only");
    expect(await editor.outline()).toEqual([]);
  });

  it("says the format cannot be pasted for other content", async () => {
    editor.copyFromAnotherApp({ text: "just some words" });

    expect(await editor.paste()).toBe(false);

    expect(editor.pasteNotice()).toBe("unsupported");
  });

  it.each([
    ["malformed", "<svg><path d='M0,0 L'"],
    ["shapeless", "<svg></svg>"],
    ["without extent", '<svg><path d="M5,5 L5,5"/></svg>'],
  ])("says an SVG that is %s cannot be read", async (_name, text) => {
    editor.copyFromAnotherApp({ text });

    expect(await editor.paste()).toBe(false);

    expect(editor.pasteNotice()).toBe("invalid-svg");
    expect(await editor.outline()).toEqual([]);
  });

  it("does not paste the last copy instead of an SVG it cannot read", async () => {
    await editor.draw({
      contours: [
        {
          points: [
            [0, 0],
            [10, 0],
            [10, 10],
          ],
          closed: true,
        },
      ],
    });
    editor.selectAll();
    await editor.copy();
    editor.copyFromAnotherApp({ text: "<svg></svg>" });
    const before = await editor.outline();

    expect(await editor.paste()).toBe(false);

    expect(await editor.outline()).toEqual(before);
  });

  it("says nothing for an empty clipboard", async () => {
    expect(await editor.paste()).toBe(false);

    expect(editor.pasteNotice()).toBeNull();
  });

  it("pastes what it can and says what it left out", async () => {
    editor.copyFromAnotherApp({
      text: '<svg><rect width="10" height="10"/><text>Hi</text><image href="a.png"/></svg>',
    });

    expect(await editor.paste()).toBe(true);

    expect(await editor.outline()).toHaveLength(1);
    expect(editor.pasteNotice()).toBe("partial");
  });

  it("treats a document of only text as a format it cannot paste", async () => {
    editor.copyFromAnotherApp({ text: "<svg><text>Hi</text></svg>" });

    expect(await editor.paste()).toBe(false);

    expect(editor.pasteNotice()).toBe("unsupported");
  });
});

describe("pasting where there is no drawing to paste into", () => {
  const variable = useTestEditor({ axes: [WEIGHT] });

  it("says to open a glyph and pick a master, inserts nothing, and keeps the offset", async () => {
    variable.setLocation({ wght: 550 });
    variable.copyFromAnotherApp({ text: SQUARE_SVG });

    expect(await variable.paste()).toBe(false);

    expect(variable.pasteNotice()).toBe("no-destination");
    expect(await variable.outline()).toEqual([]);

    variable.setLocation({ wght: 400 });
    expect(await variable.paste()).toBe(true);
    expect(extent(await variable.outline())).toEqual([0, 0, 1000, 1000]);
  });

  it("says nothing between masters when the clipboard is empty", async () => {
    variable.setLocation({ wght: 550 });

    expect(await variable.paste()).toBe(false);

    expect(variable.pasteNotice()).toBeNull();
  });
});

describe("pasting into a drawing the user cannot see", () => {
  it("leaves the glyph a grid selection shows alone, and keeps the offset", async () => {
    await editor.addGlyph("B", 66);
    editor.copyFromAnotherApp({ text: SQUARE_SVG });
    await editor.selectGlyphInOverview("B");

    expect(await editor.pasteFromMenu()).toBe(false);

    expect(editor.pasteNotice()).toBe("no-destination");
    expect(await editor.outline()).toEqual([]);

    await editor.openGlyph("B");
    expect(await editor.pasteFromMenu()).toBe(true);
    expect(extent(await editor.outline())).toEqual([0, 0, 1000, 1000]);
  });

  it("still pastes what Shift copied into the open glyph", async () => {
    await editor.openGlyph("A");
    await editor.draw({
      contours: [
        {
          points: [
            [0, 0],
            [10, 0],
            [10, 10],
          ],
          closed: true,
        },
      ],
    });
    editor.selectAll();
    await editor.copy();

    expect(await editor.pasteFromMenu()).toBe(true);

    expect(await editor.outline()).toHaveLength(2);
  });
});

describe("pasting while the destination changes", () => {
  const variable = useTestEditor({ axes: [WEIGHT] });

  it("inserts nothing, says nothing and keeps the offset when it changed before the content was read", async () => {
    variable.copyFromAnotherApp({ text: SQUARE_SVG });

    const queued = [variable.paste(), variable.paste()];
    variable.setLocation({ wght: 550 });

    expect(await Promise.all(queued)).toEqual([false, false]);
    expect(variable.pasteNotice()).toBeNull();

    variable.setLocation({ wght: 400 });
    expect(await variable.paste()).toBe(true);
    expect(extent(await variable.outline())).toEqual([0, 0, 1000, 1000]);
  });

  it("lets the next paste through after one that was rejected", async () => {
    variable.copyFromAnotherApp({ text: "not a drawing" });
    expect(await variable.paste()).toBe(false);

    variable.copyFromAnotherApp({ text: SQUARE_SVG });
    expect(await variable.paste()).toBe(true);
    expect(extent(await variable.outline())).toEqual([0, 0, 1000, 1000]);
  });
});

import { beforeEach, describe, expect, it } from "vitest";
import type { Point2D } from "@shift/geo";
import { expectEdit } from "@/testing/expectEdit";
import { rect } from "@/testing/fixtures";
import { FONTS, startEditorWith, useTestEditor } from "@/testing/fontFixture";
import { WEIGHT } from "@/testing/fonts";
import type { EditorTestSurface, Modifiers } from "@/testing/surface";

// The bottom-right corner of a 200 square is a right angle at (300, 100),
// with its bisector running up and to the left.
const SQUARE = { contours: [rect(100, 100, 200, 200, { bottomRight: "corner" })] };
const TOWARD_INSIDE = { x: -Math.SQRT1_2, y: Math.SQRT1_2 };
const HALF_ANGLE_SINE = Math.SQRT1_2;

const SHARP_TYPES = ["onCurve", "onCurve", "onCurve", "onCurve"];
const ROUNDED_TYPES = [
  "onCurve",
  "onCurve",
  "offCurve",
  "offCurve",
  "onCurve",
  "onCurve",
  "onCurve",
];

const editor = useTestEditor();
beforeEach(() => {
  editor.selectTool("select");
});

/** The point types of the confirmed outline, in contour order. */
async function pointTypes(surface: EditorTestSurface): Promise<string[]> {
  const outline = await surface.outline();
  return outline.flatMap((contour) => contour.points.map((point) => point.pointType));
}

/** Drags the corner's dot so the radius becomes `radius`, as a user pulling it along the bisector. */
async function dragRadiusTo(
  surface: EditorTestSurface,
  radius: number,
  modifiers?: Modifiers,
): Promise<void> {
  const widget = surface.cornerWidget();
  if (!widget) throw new Error("no corner widget to drag");

  const along = (radius - widget.radius) / HALF_ANGLE_SINE;
  const to: Point2D = {
    x: widget.position.x + TOWARD_INSIDE.x * along,
    y: widget.position.y + TOWARD_INSIDE.y * along,
  };
  await surface.dragFrom(widget.position, to, modifiers);
}

/** The outline one undo step back, with that step redone afterwards. */
async function previousOutline(): Promise<Awaited<ReturnType<typeof editor.outline>>> {
  await editor.undo();
  const outline = await editor.outline();
  await editor.redo();
  return outline;
}

/** Draws the square and selects its bottom-right corner. */
async function drawAndSelectCorner() {
  const ids = await editor.draw(SQUARE);
  editor.select([ids.corner]);
  return ids;
}

describe("dragging a corner's dot rounds the corner", () => {
  it("rounds a sharp corner, as one undoable edit that survives reopening", async () => {
    const { corner } = await drawAndSelectCorner();

    await expectEdit(
      editor,
      (e) => dragRadiusTo(e, 20),
      async (e) => {
        expect(await e.point(corner)).toBeNear({ x: 280, y: 100 });
        expect(await pointTypes(e)).toEqual(ROUNDED_TYPES);
      },
    );
  });

  it("shows the dot inside a sharp corner, and none without a selection", async () => {
    const { corner } = await drawAndSelectCorner();

    expect(editor.cornerWidget()).toMatchObject({
      radius: 0,
      position: {
        x: expect.closeTo(300 - 16 * Math.SQRT1_2, 3),
        y: expect.closeTo(100 + 16 * Math.SQRT1_2, 3),
      },
    });

    editor.select([]);
    expect(editor.cornerWidget()).toBeNull();
    expect(await editor.point(corner)).toBeNear({ x: 300, y: 100 });
  });

  it("follows the pointer from where it went down, without jumping", async () => {
    const { corner } = await drawAndSelectCorner();
    const widget = editor.cornerWidget()!;

    // Pressing 5 units off the dot's centre and moving 10 along the bisector adds 10·sin 45° of radius.
    const pressed = { x: widget.position.x + 3, y: widget.position.y + 4 };
    const to = { x: pressed.x - 10 * Math.SQRT1_2, y: pressed.y + 10 * Math.SQRT1_2 };
    await editor.dragFrom(pressed, to);

    expect(editor.cornerWidget()).toMatchObject({
      radius: expect.closeTo(10 * HALF_ANGLE_SINE, 6),
    });
    expect(await editor.point(corner)).toBeNear({ x: 300 - 10 * HALF_ANGLE_SINE, y: 100 });
  });

  it("makes a rounded corner bigger, then smaller", async () => {
    const { corner } = await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);

    await dragRadiusTo(editor, 40);
    expect(await editor.point(corner)).toBeNear({ x: 260, y: 100 });
    expect(editor.cornerWidget()).toMatchObject({ radius: expect.closeTo(40, 6) });

    await dragRadiusTo(editor, 10);
    expect(await editor.point(corner)).toBeNear({ x: 290, y: 100 });
    expect(editor.cornerWidget()).toMatchObject({ radius: expect.closeTo(10, 6) });
    expect(await pointTypes(editor)).toEqual(ROUNDED_TYPES);
  });

  it("restores the sharp corner at radius zero", async () => {
    const { corner } = await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);

    await expectEdit(
      editor,
      (e) => dragRadiusTo(e, 0),
      async (e) => {
        expect(await e.point(corner)).toBeNear({ x: 300, y: 100 });
        expect(await pointTypes(e)).toEqual(SHARP_TYPES);
      },
    );
  });

  it("leaves the dot at rest on the restored corner", async () => {
    await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);

    await dragRadiusTo(editor, 0);

    expect(editor.cornerWidget()).toMatchObject({ radius: 0 });
  });

  it("stops at the largest radius the edges allow", async () => {
    // Taller than the square, so the dot at the largest radius clears the far corners and stays visible.
    const { corner } = await editor.draw({
      contours: [rect(100, 100, 200, 400, { bottomRight: "corner" })],
    });
    editor.select([corner]);

    await dragRadiusTo(editor, 10_000);

    const widget = editor.cornerWidget()!;
    expect(widget.radius).toBeCloseTo(widget.maxRadius, 6);
    expect(widget.maxRadius).toBeLessThan(200);
  });

  it("previews while held and puts the corner back when canceled", async () => {
    await drawAndSelectCorner();
    const before = await editor.outline();
    const widget = editor.cornerWidget()!;

    editor.holdDragFrom(widget.position, {
      x: widget.position.x - 20,
      y: widget.position.y + 20,
    });
    expect(editor.drawnOutline().flatMap((contour) => contour.points)).toHaveLength(7);

    editor.cancelGesture();
    await editor.settle();

    expect(await editor.outline()).toEqual(before);
    expect(editor.drawnOutline()).toEqual(before);
  });

  it("keeps the same point ids from every preview frame through the commit", async () => {
    await drawAndSelectCorner();
    const widget = editor.cornerWidget()!;
    const pulledBy = (along: number): Point2D => ({
      x: widget.position.x + TOWARD_INSIDE.x * along,
      y: widget.position.y + TOWARD_INSIDE.y * along,
    });
    const pointIds = (outline: Awaited<ReturnType<typeof editor.outline>>) =>
      outline.flatMap((contour) => contour.points.map((point) => point.id));

    editor.holdDragFrom(widget.position, pulledBy(10));
    const firstFrame = pointIds(editor.drawnOutline());
    expect(firstFrame).toHaveLength(7);

    for (const along of [20, 35, 15]) {
      editor.moveHeldTo(pulledBy(along));
      expect(pointIds(editor.drawnOutline())).toEqual(firstFrame);
    }
    await editor.releaseAt(pulledBy(15));

    expect(pointIds(await editor.outline())).toEqual(firstFrame);
  });

  it("records nothing when the drag ends where it began", async () => {
    await drawAndSelectCorner();
    const sharp = await editor.outline();
    await dragRadiusTo(editor, 20);

    const widget = editor.cornerWidget()!;
    editor.holdDragFrom(widget.position, { x: widget.position.x - 30, y: widget.position.y + 30 });
    await editor.releaseAt(widget.position);
    await editor.undo();

    expect(await editor.outline()).toEqual(sharp);
  });

  it("keeps the corner sharp, selected and unrecorded when a held drag returns to a radius under the smallest fillet", async () => {
    const { corner } = await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);
    await dragRadiusTo(editor, 0);
    const sharp = await editor.outline();
    const before = await previousOutline();

    const widget = editor.cornerWidget()!;
    const pulledBy = (radius: number): Point2D => {
      const along = radius / HALF_ANGLE_SINE;
      return {
        x: widget.position.x + TOWARD_INSIDE.x * along,
        y: widget.position.y + TOWARD_INSIDE.y * along,
      };
    };

    editor.holdDragFrom(widget.position, pulledBy(20));
    expect(editor.drawnOutline().flatMap((contour) => contour.points)).toHaveLength(7);

    editor.moveHeldTo(pulledBy(1e-6));
    expect(editor.drawnOutline()).toEqual(sharp);

    await editor.releaseAt(pulledBy(1e-6));

    expect(editor.drawnOutline()).toEqual(sharp);
    expect(await editor.outline()).toEqual(sharp);
    expect(editor.cornerWidget()).toMatchObject({ radius: 0 });
    expect(editor.selectionIds()).toEqual([corner]);

    await editor.undo();
    expect(await editor.outline()).toEqual(before);
  });

  it("keeps the selection and the dot when the dot is clicked without dragging", async () => {
    const { corner } = await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);
    await dragRadiusTo(editor, 0);
    const sharp = await editor.outline();
    const before = await previousOutline();
    const widget = editor.cornerWidget()!;

    await editor.clickAt(widget.position);

    expect(editor.selectionIds()).toEqual([corner]);
    expect(editor.cornerWidget()).toMatchObject({ radius: 0 });
    expect(await editor.outline()).toEqual(sharp);

    await editor.undo();
    expect(await editor.outline()).toEqual(before);
  });

  it("hides the dot while a point sits under it, and a click there selects that point", async () => {
    const { corner, under } = await editor.draw({
      contours: [
        rect(100, 100, 200, 200, { bottomRight: "corner" }),
        rect(289, 111, 10, 10, { bottomLeft: "under" }),
      ],
    });
    editor.select([corner]);

    expect(editor.cornerWidget()).toBeNull();

    await editor.clickAt({ x: 289, y: 111 });

    expect(editor.selectionIds()).toEqual([under]);
  });

  it("adds the point under the dot to the selection on shift-click", async () => {
    const { corner, under } = await editor.draw({
      contours: [
        rect(100, 100, 200, 200, { bottomRight: "corner" }),
        rect(289, 111, 10, 10, { bottomLeft: "under" }),
      ],
    });
    editor.select([corner]);

    await editor.clickAt({ x: 289, y: 111 }, { shiftKey: true });

    expect(editor.selectionIds()).toEqual([corner, under]);
  });

  it("leaves the selection and the corner alone on shift-click of the dot", async () => {
    const { corner } = await drawAndSelectCorner();
    const sharp = await editor.outline();
    const widget = editor.cornerWidget()!;

    await editor.clickAt(widget.position, { shiftKey: true });

    expect(editor.selectionIds()).toEqual([corner]);
    expect(editor.cornerWidget()).toMatchObject({ radius: 0 });
    expect(await editor.outline()).toEqual(sharp);
  });

  it("changes nothing when the dot is double-clicked", async () => {
    const { corner } = await drawAndSelectCorner();
    const sharp = await editor.outline();
    const widget = editor.cornerWidget()!;

    await editor.doubleClickAt(widget.position);

    expect(editor.selectionIds()).toEqual([corner]);
    expect(await editor.outline()).toEqual(sharp);
    expect(await editor.point(corner)).toMatchObject({ smooth: false });
  });

  it("still toggles smooth when the corner point itself is double-clicked", async () => {
    const { corner } = await drawAndSelectCorner();

    await editor.doubleClickAt({ x: 300, y: 100 });

    expect(await editor.point(corner)).toMatchObject({ smooth: true });
  });

  it("shows no dot for a corner that was reshaped by hand", async () => {
    const { corner } = await drawAndSelectCorner();
    await dragRadiusTo(editor, 20);
    const farEnd = (await editor.outline())[0]!.points[0]!.id;

    await editor.dragPoint(farEnd, { x: 0, y: 30 });
    editor.select([corner]);

    expect(editor.cornerWidget()).toBeNull();
  });

  it("shows no dot with two points selected", async () => {
    const { corner } = await editor.draw(SQUARE);
    const other = (await editor.outline())[0]!.points[2]!.id;
    editor.select([corner, other]);

    expect(editor.cornerWidget()).toBeNull();
  });
});

describe("a corner at the largest radius", () => {
  /** The pointer position for a pull of `along` units past the dot's resting spot, along the bisector. */
  function pulledBy(widget: { position: Point2D }, along: number): Point2D {
    return {
      x: widget.position.x + TOWARD_INSIDE.x * along,
      y: widget.position.y + TOWARD_INSIDE.y * along,
    };
  }

  it("keeps the dot visible through its own drag, and grabbable after release", async () => {
    const { corner } = await drawAndSelectCorner();
    const widget = editor.cornerWidget()!;

    editor.holdDragFrom(widget.position, pulledBy(widget, 10_000));

    const held = editor.cornerWidget();
    expect(held).not.toBeNull();
    expect(held!.radius).toBeCloseTo(held!.maxRadius, 6);

    await editor.releaseAt(pulledBy(widget, 10_000));

    const atMax = editor.cornerWidget();
    expect(atMax).not.toBeNull();
    expect(atMax!.radius).toBeCloseTo(atMax!.maxRadius, 6);

    await dragRadiusTo(editor, 0);

    expect(editor.cornerWidget()).toMatchObject({ radius: 0 });
    expect(await editor.point(corner)).toBeNear({ x: 300, y: 100 });
    expect(await pointTypes(editor)).toEqual(SHARP_TYPES);
  });

  it("keeps the dot under the pointer through a drag that returns to where it began", async () => {
    await drawAndSelectCorner();
    await dragRadiusTo(editor, 10_000);
    const resting = editor.cornerWidget()!;
    const away = pulledBy(resting, -10);

    // The press is on the dot; the first move passes the 3px drag threshold.
    editor.holdDragFrom(resting.position, away);
    const pulled = editor.cornerWidget()!;
    expect(pulled.position.x).toBeCloseTo(away.x, 6);
    expect(pulled.position.y).toBeCloseTo(away.y, 6);
    expect(pulled.radius).toBeLessThan(resting.radius);

    editor.moveHeldTo(resting.position);

    const back = editor.cornerWidget()!;
    expect(back.position.x).toBeCloseTo(resting.position.x, 6);
    expect(back.position.y).toBeCloseTo(resting.position.y, 6);
    expect(back.radius).toBeCloseTo(resting.radius, 6);
    await editor.releaseAt(resting.position);
  });
});

describe("the dot at other zooms", () => {
  const SMALL = { contours: [rect(100, 100, 24, 24, { bottomRight: "corner" })] };

  it.each([0.25, 4, 32])("is shown and draggable for a large corner at zoom %s", async (zoom) => {
    const { corner } = await drawAndSelectCorner();
    editor.setZoom(zoom);

    const widget = editor.cornerWidget();
    expect(widget).not.toBeNull();
    const offset = Math.hypot(widget!.position.x - 300, widget!.position.y - 100);
    expect(offset).toBeCloseTo(16 * editor.pixelSize(), 3);

    await dragRadiusTo(editor, 20);

    expect(await editor.point(corner)).toBeNear({ x: 280, y: 100 });
  });

  it("shows the dot at a clear spot between two points a hit area from each side", async () => {
    // A radius-10 right angle puts the circle centre 10√2 from the vertex. These two points
    // sit -0.749 and 31.749 from it along the bisector, so only offsets 15.25 to 15.75 are clear.
    const centreReach = 10 * Math.SQRT2;
    const onBisector = (offset: number): Point2D => ({
      x: 300 + TOWARD_INSIDE.x * (centreReach + offset),
      y: 100 + TOWARD_INSIDE.y * (centreReach + offset),
    });
    const { corner, near, far } = await editor.draw({
      contours: [
        rect(100, 100, 200, 200, { bottomRight: "corner" }),
        {
          points: [
            { x: 500, y: 500, name: "near" },
            { x: 600, y: 500, name: "far" },
          ],
        },
      ],
    });
    editor.select([corner]);
    await dragRadiusTo(editor, 10);
    editor.setZoom(1);
    const unsnapped = { shiftKey: false, altKey: false, accelKey: true };
    const [nearAt, farAt] = [onBisector(-0.749), onBisector(31.749)];
    await editor.dragPoint(near, { x: nearAt.x - 500, y: nearAt.y - 500 }, unsnapped);
    await editor.dragPoint(far, { x: farAt.x - 600, y: farAt.y - 500 }, unsnapped);
    editor.select([corner]);

    const widget = editor.cornerWidget();

    expect(widget).not.toBeNull();
    const offset = Math.hypot(widget!.position.x - 300, widget!.position.y - 100) - centreReach;
    expect(offset).toBeGreaterThanOrEqual(15.25 - 1e-3);
    expect(offset).toBeLessThanOrEqual(15.75 + 1e-3);
  });

  it("is hidden for a corner too small on screen, and shown once zoomed in", async () => {
    const { corner } = await editor.draw(SMALL);
    editor.select([corner]);

    editor.setZoom(0.01);
    expect(editor.cornerWidget()).toBeNull();

    editor.setZoom(0.25);
    expect(editor.cornerWidget()).toBeNull();

    editor.setZoom(4);
    expect(editor.cornerWidget()).not.toBeNull();
  });
});

describe("an open contour's interior corner", () => {
  const OPEN = { points: [[100, 100], { x: 300, y: 100, name: "corner" }, [300, 300]] } as const;

  it("rounds, then sharpens back to its three points", async () => {
    const { corner } = await editor.draw({ contours: [OPEN] });
    editor.select([corner]);

    await dragRadiusTo(editor, 20);

    expect(await editor.point(corner)).toBeNear({ x: 280, y: 100 });
    expect(await pointTypes(editor)).toEqual([
      "onCurve",
      "onCurve",
      "offCurve",
      "offCurve",
      "onCurve",
      "onCurve",
    ]);
    expect(await editor.outline()).toMatchObject([{ closed: false }]);

    await dragRadiusTo(editor, 0);

    expect(await editor.point(corner)).toBeNear({ x: 300, y: 100 });
    expect(await pointTypes(editor)).toEqual(["onCurve", "onCurve", "onCurve"]);
  });
});

describe("a glyph drawn in several masters", () => {
  const multiMaster = useTestEditor({ axes: [WEIGHT], sources: { Bold: { wght: 700 } } });
  const REGULAR_SQUARE = { contours: [rect(100, 100, 200, 200, { bottomRight: "corner" })] };
  const BOLD_SQUARE = { contours: [rect(100, 100, 300, 300, { bottomRight: "corner" })] };
  const ALT = { altKey: true };
  // A 20-unit fillet on the Regular square's corner: a setback of 20 with handles of 11.0457.
  const REGULAR_ROUNDED = {
    contours: [
      {
        closed: true,
        points: [
          [100, 100],
          [280, 100],
          { x: 291.0457, y: 100, off: true },
          { x: 300, y: 108.9543, off: true },
          { x: 300, y: 120, name: "end" },
          [300, 300],
          [100, 300],
        ],
      },
    ],
  } as const;

  /** Draws a square in each master and selects the Regular one's bottom-right corner. */
  async function drawBothMasters() {
    multiMaster.selectTool("select");
    await multiMaster.clickSource("Regular");
    const regular = await multiMaster.draw(REGULAR_SQUARE);
    await multiMaster.clickSource("Bold");
    const bold = await multiMaster.draw(BOLD_SQUARE);
    await multiMaster.clickSource("Regular");
    multiMaster.select([regular.corner]);
    return { ...regular, boldCorner: bold.corner };
  }

  /** Each master's contours as the authored layers hold them. */
  async function authoredMasters() {
    const [regular, bold] = await Promise.all([
      multiMaster.layerAt("Regular"),
      multiMaster.layerAt("Bold"),
    ]);
    return { regular: regular.contours, bold: bold.contours };
  }

  /** How many points each master's outline has as authored. */
  async function pointCounts() {
    const { regular, bold } = await authoredMasters();
    return {
      regular: regular.flatMap((contour) => contour.points).length,
      bold: bold.flatMap((contour) => contour.points).length,
    };
  }

  it("shows the dot while the other master has no drawing of the glyph", async () => {
    multiMaster.selectTool("select");
    const { corner } = await multiMaster.draw(SQUARE);
    multiMaster.select([corner]);

    expect(multiMaster.cornerWidget()).toMatchObject({ radius: 0 });
  });

  describe("a plain drag", () => {
    it("rounds the corner in the edited master only, as one undo step that redoes", async () => {
      const { corner } = await drawBothMasters();
      const sharp = await authoredMasters();

      await dragRadiusTo(multiMaster, 20);

      expect(await multiMaster.point(corner)).toBeNear({ x: 280, y: 100 });
      const rounded = await authoredMasters();
      expect(rounded.bold).toEqual(sharp.bold);
      expect(await pointCounts()).toEqual({ regular: 7, bold: 4 });

      await multiMaster.undo();
      expect(await authoredMasters()).toEqual(sharp);

      await multiMaster.redo();
      expect(await authoredMasters()).toEqual(rounded);
    });

    it("drags the dot of one point with both masters selected and unmatched, reading no other master", async () => {
      const { corner } = await drawBothMasters();
      // Rounding the Regular corner leaves its drawing with 7 points against the Bold one's 4.
      await dragRadiusTo(multiMaster, 20);
      expect(await pointCounts()).toEqual({ regular: 7, bold: 4 });

      const before = await authoredMasters();
      const topRight = before.regular[0]?.points[5];
      if (!topRight) throw new Error("the rounded square has no sixth point");
      multiMaster.clickSource("Bold", "toggle");
      multiMaster.select([topRight.id]);
      const widget = multiMaster.cornerWidget()!;
      const to = { x: widget.position.x - 20, y: widget.position.y - 20 };

      multiMaster.holdDragFrom(widget.position, to);

      expect(multiMaster.toolCursor()).toBe("default");
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(before.bold);

      await multiMaster.releaseAt(to);

      const after = await authoredMasters();
      expect(after.bold).toEqual(before.bold);
      expect(after.regular).not.toEqual(before.regular);
      expect(await multiMaster.point(corner)).toBeNear({ x: 280, y: 100 });
    });

    it("previews and commits the edited master alone, and puts it back when canceled", async () => {
      await drawBothMasters();
      const sharp = await authoredMasters();
      const widget = multiMaster.cornerWidget()!;

      multiMaster.holdDragFrom(widget.position, {
        x: widget.position.x - 20,
        y: widget.position.y + 20,
      });
      expect(
        multiMaster.drawnOutlineAt("Regular").flatMap((contour) => contour.points),
      ).toHaveLength(7);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(sharp.bold);

      multiMaster.cancelGesture();
      await multiMaster.settle();

      expect(await authoredMasters()).toEqual(sharp);
      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(sharp.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(sharp.bold);
    });

    it("lets the other master match again once its corner is rounded the same way", async () => {
      const { corner, boldCorner } = await drawBothMasters();
      await dragRadiusTo(multiMaster, 20);
      await multiMaster.clickSource("Bold");
      multiMaster.select([boldCorner]);
      expect(await pointCounts()).toEqual({ regular: 7, bold: 4 });

      await dragRadiusTo(multiMaster, 20);

      expect(await pointCounts()).toEqual({ regular: 7, bold: 7 });
      // With the masters lined up again, Alt rounds both together.
      await dragRadiusTo(multiMaster, 30, ALT);
      expect(await multiMaster.point(boldCorner)).toBeNear({ x: 370, y: 100 });
      await multiMaster.clickSource("Regular");
      expect(await multiMaster.point(corner)).toBeNear({ x: 270, y: 100 });
    });

    it("ends only when an edit from elsewhere reaches the edited master, and not for another master", async () => {
      await drawBothMasters();
      const sharp = await authoredMasters();
      const widget = multiMaster.cornerWidget()!;
      const to = { x: widget.position.x - 15, y: widget.position.y + 15 };
      multiMaster.holdDragFrom(widget.position, to);

      const corners = sharp.bold[0]!.points;
      await multiMaster.movePointsFromElsewhere("Bold", [
        { id: corners[2]!.id, position: { x: corners[2]!.x + 5, y: corners[2]!.y } },
      ]);
      const changedBold = (await multiMaster.layerAt("Bold")).contours;
      expect(changedBold).not.toEqual(sharp.bold);

      // The drag runs on: a later frame still reshapes Regular, and Bold shows the change.
      const midway = multiMaster.drawnOutlineAt("Regular");
      multiMaster.moveHeldTo({ x: to.x - 10, y: to.y + 10 });
      expect(multiMaster.drawnOutlineAt("Regular")).not.toEqual(midway);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(changedBold);

      await multiMaster.releaseAt({ x: to.x - 10, y: to.y + 10 });

      const committed = await authoredMasters();
      expect(committed.bold).toEqual(changedBold);
      expect(committed.regular.flatMap((contour) => contour.points)).toHaveLength(7);
    });
  });

  describe("a drag with Alt held when the pointer goes down", () => {
    it("rounds the corner in every master as one undo step", async () => {
      const { corner } = await drawBothMasters();
      const sharp = await authoredMasters();
      expect(multiMaster.cornerWidget()).toMatchObject({ radius: 0 });

      await dragRadiusTo(multiMaster, 20, ALT);

      expect(await multiMaster.point(corner)).toBeNear({ x: 280, y: 100 });
      expect(await multiMaster.point(corner, { source: { name: "Bold" } })).toBeNear({
        x: 380,
        y: 100,
      });
      expect(await pointCounts()).toEqual({ regular: 7, bold: 7 });

      await multiMaster.undo();
      expect(await authoredMasters()).toEqual(sharp);
    });

    it("restores both masters on undo and puts both back on redo", async () => {
      await drawBothMasters();
      await dragRadiusTo(multiMaster, 20, ALT);
      const rounded = await authoredMasters();

      await multiMaster.undo();
      const undone = await pointCounts();
      await multiMaster.redo();

      expect(undone).toEqual({ regular: 4, bold: 4 });
      expect(await authoredMasters()).toEqual(rounded);
    });

    it("puts both masters back when the drag is canceled", async () => {
      await drawBothMasters();
      const sharp = await authoredMasters();
      const widget = multiMaster.cornerWidget()!;

      multiMaster.holdDragFrom(
        widget.position,
        { x: widget.position.x - 20, y: widget.position.y + 20 },
        ALT,
      );
      expect(
        multiMaster.drawnOutlineAt("Regular").flatMap((contour) => contour.points),
      ).toHaveLength(7);
      expect(multiMaster.drawnOutlineAt("Bold").flatMap((contour) => contour.points)).toHaveLength(
        7,
      );

      multiMaster.cancelGesture();
      await multiMaster.settle();

      expect(await authoredMasters()).toEqual(sharp);
      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(sharp.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(sharp.bold);
    });

    it("shows the outlines it commits in every master", async () => {
      await drawBothMasters();
      const widget = multiMaster.cornerWidget()!;
      const to = { x: widget.position.x - 15, y: widget.position.y + 15 };

      multiMaster.holdDragFrom(widget.position, to, ALT);
      const previewed = {
        regular: multiMaster.drawnOutlineAt("Regular"),
        bold: multiMaster.drawnOutlineAt("Bold"),
      };
      await multiMaster.releaseAt(to, ALT);

      expect(await authoredMasters()).toEqual(previewed);
    });

    it("rounds only the edited master when the masters do not all line up", async () => {
      await drawBothMasters();
      await dragRadiusTo(multiMaster, 20);
      const rounded = await authoredMasters();

      await dragRadiusTo(multiMaster, 30, ALT);

      const after = await authoredMasters();
      expect(after.bold).toEqual(rounded.bold);
      expect(after.regular).not.toEqual(rounded.regular);
      expect(await multiMaster.point(rounded.regular[0]!.points[4]!.id)).toBeNear({
        x: 300,
        y: 130,
      });
    });

    it("rounds only the edited master when the other master turns the other way", async () => {
      multiMaster.selectTool("select");
      await multiMaster.clickSource("Regular");
      const { corner } = await multiMaster.draw(REGULAR_SQUARE);
      await multiMaster.clickSource("Bold");
      await multiMaster.draw({
        contours: [
          {
            closed: true,
            points: [
              [100, 100],
              [100, 400],
              [400, 400],
              [400, 100],
            ],
          },
        ],
      });
      await multiMaster.clickSource("Regular");
      multiMaster.select([corner]);
      const before = await authoredMasters();

      await dragRadiusTo(multiMaster, 20, ALT);

      const after = await authoredMasters();
      expect(after.bold).toEqual(before.bold);
      expect(after.regular.flatMap((contour) => contour.points)).toHaveLength(7);
    });

    it("keeps its scope when Alt is released mid-drag", async () => {
      await drawBothMasters();
      const widget = multiMaster.cornerWidget()!;
      const to = { x: widget.position.x - 15, y: widget.position.y + 15 };

      multiMaster.holdDragFrom(widget.position, to, ALT);
      multiMaster.moveHeldTo({ x: to.x - 5, y: to.y + 5 }, { altKey: false });
      expect(multiMaster.drawnOutlineAt("Bold").flatMap((contour) => contour.points)).toHaveLength(
        7,
      );
      await multiMaster.releaseAt({ x: to.x - 5, y: to.y + 5 }, { altKey: false });

      expect(await pointCounts()).toEqual({ regular: 7, bold: 7 });
    });
  });

  it("keeps its scope when Alt is pressed mid-drag of a plain drag", async () => {
    await drawBothMasters();
    const sharp = await authoredMasters();
    const widget = multiMaster.cornerWidget()!;
    const to = { x: widget.position.x - 15, y: widget.position.y + 15 };

    multiMaster.holdDragFrom(widget.position, to);
    multiMaster.moveHeldTo({ x: to.x - 5, y: to.y + 5 }, ALT);
    expect(multiMaster.drawnOutlineAt("Bold")).toEqual(sharp.bold);
    await multiMaster.releaseAt({ x: to.x - 5, y: to.y + 5 }, ALT);

    expect(await pointCounts()).toEqual({ regular: 7, bold: 4 });
    expect((await authoredMasters()).bold).toEqual(sharp.bold);
  });

  describe("an Alt drag when an edit from elsewhere reaches a master", () => {
    /** Holds an Alt drag of the Regular corner's dot, 15 units along the bisector from where it rests. */
    function holdAltDragOfRegularDot(): Point2D {
      const widget = multiMaster.cornerWidget()!;
      const to = { x: widget.position.x - 15, y: widget.position.y + 15 };
      multiMaster.holdDragFrom(widget.position, to, ALT);
      return to;
    }

    it("ends the drag when an edit that keeps the masters compatible reaches one, and plans no radius from the changed drawing", async () => {
      await drawBothMasters();
      await dragRadiusTo(multiMaster, 20, ALT);
      const rounded = await authoredMasters();
      const to = holdAltDragOfRegularDot();
      expect(multiMaster.drawnOutlineAt("Regular")).not.toEqual(rounded.regular);

      // Another writer makes Bold's fillet 30 where it was 20; the drag was at 20 in both.
      const fillet = rounded.bold[0]!.points;
      await multiMaster.movePointsFromElsewhere("Bold", [
        { id: fillet[1]!.id, position: { x: 370, y: 100 } },
        { id: fillet[2]!.id, position: { x: 386.5685, y: 100 } },
        { id: fillet[3]!.id, position: { x: 400, y: 113.4315 } },
        { id: fillet[4]!.id, position: { x: 400, y: 130 } },
      ]);
      const changedBold = (await multiMaster.layerAt("Bold")).contours;
      expect(changedBold).not.toEqual(rounded.bold);

      // The gesture ended: Regular shows its accepted drawing and Bold the change, whatever frames follow.
      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(rounded.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(changedBold);
      multiMaster.moveHeldTo({ x: to.x - 10, y: to.y + 10 }, ALT);
      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(rounded.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(changedBold);

      await multiMaster.releaseAt(to, ALT);

      expect(await authoredMasters()).toEqual({ regular: rounded.regular, bold: changedBold });
    });

    it("ends the drag when an edit stops the masters lining up, which it accepts", async () => {
      await drawBothMasters();
      const sharp = await authoredMasters();
      const to = holdAltDragOfRegularDot();

      // Another writer moves Bold's points one place along, so its contour starts elsewhere.
      const points = sharp.bold.flatMap((contour) => contour.points);
      await multiMaster.movePointsFromElsewhere(
        "Bold",
        points.map((point, index) => {
          const next = points[(index + 1) % points.length]!;
          return { id: point.id, position: { x: next.x, y: next.y } };
        }),
      );
      const changedBold = (await multiMaster.layerAt("Bold")).contours;
      expect(changedBold).not.toEqual(sharp.bold);

      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(sharp.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(changedBold);

      await multiMaster.releaseAt(to, ALT);

      expect(await authoredMasters()).toEqual({ regular: sharp.regular, bold: changedBold });
    });

    it("keeps the change from elsewhere when the drag it ended is canceled", async () => {
      await drawBothMasters();
      await dragRadiusTo(multiMaster, 20, ALT);
      const rounded = await authoredMasters();
      holdAltDragOfRegularDot();

      const fillet = rounded.bold[0]!.points;
      await multiMaster.movePointsFromElsewhere("Bold", [
        { id: fillet[4]!.id, position: { x: 400, y: 125 } },
      ]);
      const changedBold = (await multiMaster.layerAt("Bold")).contours;

      multiMaster.cancelGesture();
      await multiMaster.settle();

      expect(multiMaster.drawnOutlineAt("Regular")).toEqual(rounded.regular);
      expect(multiMaster.drawnOutlineAt("Bold")).toEqual(changedBold);
      expect(await authoredMasters()).toEqual({ regular: rounded.regular, bold: changedBold });
    });
  });

  it("shows the dot when only one master has the corner rounded, from either master", async () => {
    multiMaster.selectTool("select");
    await multiMaster.clickSource("Regular");
    const { end } = await multiMaster.draw(REGULAR_ROUNDED);
    await multiMaster.clickSource("Bold");
    const bold = await multiMaster.draw(BOLD_SQUARE);
    await multiMaster.clickSource("Regular");
    multiMaster.select([end]);

    expect(multiMaster.cornerWidget()).toMatchObject({ radius: expect.closeTo(20, 3) });

    await multiMaster.clickSource("Bold");
    multiMaster.select([bold.corner]);

    expect(multiMaster.cornerWidget()).toMatchObject({ radius: 0 });
  });
});

describe("a glyph shown for the first time", () => {
  it("shows the same dot in the turn its glyph is shown as after the editor settles", async () => {
    const opened = await startEditorWith({ file: FONTS.mutatorSans, glyph: "A" });
    try {
      opened.selectTool("select");

      // "I" is a rectangle in each of four masters; point 1 of its first contour is a corner.
      const read = await opened.openGlyphReadingCornerDot("I", 1);

      expect(read.dot).toMatchObject({ radius: 0 });
      expect(read.settled).toEqual(read.dot);
    } finally {
      await opened.close();
    }
  });
});

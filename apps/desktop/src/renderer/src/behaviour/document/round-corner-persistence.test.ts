import { describe, expect, it } from "vitest";
import { rect } from "@/testing/fixtures";
import { useTestEditor } from "@/testing/fontFixture";

const editor = useTestEditor();

// The bottom-right corner of a 200 square sits at (300, 100); its bisector runs up and to the left.
const SQUARE = { contours: [rect(100, 100, 200, 200, { bottomRight: "corner" })] };

describe("a rounded corner in a saved document", () => {
  it("is still recognised as round, at the same radius, after reopening", async () => {
    editor.selectTool("select");
    const { corner } = await editor.draw(SQUARE);
    editor.select([corner]);
    const widget = editor.cornerWidget()!;
    // Along the bisector, a radius of 20 takes 20 / sin 45° of travel.
    const travel = 20 / Math.SQRT1_2;
    await editor.dragFrom(widget.position, {
      x: widget.position.x - travel * Math.SQRT1_2,
      y: widget.position.y + travel * Math.SQRT1_2,
    });
    await editor.save();

    const reopened = await editor.reopen();
    try {
      reopened.selectTool("select");
      reopened.select([corner]);

      expect(reopened.cornerWidget()).toMatchObject({ radius: expect.closeTo(20, 6) });
    } finally {
      await reopened.close();
    }
  });
});

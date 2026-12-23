import { getHeapStatistics } from "node:v8";
import { performance } from "node:perf_hooks";
import { setImmediate } from "node:timers/promises";
import { describe, expect, it } from "vitest";
import type { Point2D } from "@shift/geo";
import { ascending } from "@shift/types";
import type { ShapeFixture } from "@/testing/fixtures";
import { startEditorWith, WEIGHT } from "@/testing/fontFixture";

/**
 * How long one frame of dragging a corner's dot takes when the glyph has ~2000-point contours
 * in 1, 2 and 4 masters: the pointer move, the engine rounding the corner, and the drawings shown.
 * A plain drag rounds the edited master alone; an Alt drag rounds every master at once, and is
 * measured on 2 and 4. A timing report for ADR 0002, run by hand with release wasm:
 * `SHIFT_BENCH_CORNER_DRAG=1 pnpm vitest run round-corners-frame-time` from `apps/desktop`.
 * Skipped otherwise, because timings vary by machine.
 */
const ENABLED = process.env.SHIFT_BENCH_CORNER_DRAG !== undefined;
const POINTS = 2_000;
const CORNER_INDEX = 500;
const WARM_UP_FRAMES = 20;
const FRAMES = 200;

const LOCATIONS = {
  Light: { wght: 100 },
  Bold: { wght: 700 },
  Black: { wght: 900 },
} as const;

/** The non-default masters among `names`, which a glyph with fewer masters must not have. */
function sourcesOf(names: readonly string[]): Record<string, { wght: number }> {
  return Object.fromEntries(Object.entries(LOCATIONS).filter(([name]) => names.includes(name)));
}

/** Which drawings a drag rounds: the edited master alone, or with Alt held at pointer-down, every master. */
type Scope = "plain" | "alt";

interface MasterCase {
  readonly masters: number;
  readonly names: readonly string[];
  readonly scope: Scope;
}

const ONE = { masters: 1, names: ["Regular"] };
const TWO = { masters: 2, names: ["Regular", "Bold"] };
const FOUR = { masters: 4, names: ["Regular", "Light", "Bold", "Black"] };

const CASES: readonly MasterCase[] = [
  { ...ONE, scope: "plain" },
  { ...TWO, scope: "plain" },
  { ...FOUR, scope: "plain" },
  { ...TWO, scope: "alt" },
  { ...FOUR, scope: "alt" },
];

/**
 * A square outline of `POINTS` points, collinear along its sides, whose right-angle corner at
 * `CORNER_INDEX` (bottom right) is named "corner".
 */
function square(side: number): ShapeFixture<"corner"> {
  const half = side / 2;
  const corners = [
    { x: -half, y: -half },
    { x: half, y: -half },
    { x: half, y: half },
    { x: -half, y: half },
  ];
  const perSide = POINTS / 4;
  const points = Array.from({ length: POINTS }, (_, index) => {
    const from = corners[Math.floor(index / perSide) % 4]!;
    const to = corners[(Math.floor(index / perSide) + 1) % 4]!;
    const along = (index % perSide) / perSide;
    const x = from.x + (to.x - from.x) * along;
    const y = from.y + (to.y - from.y) * along;
    return index === CORNER_INDEX ? { x, y, name: "corner" as const } : ([x, y] as const);
  });
  return { closed: true, points };
}

function median(values: readonly number[]): number {
  const sorted = [...values].sort(ascending);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
}

/** The pointer positions of a drag along the corner's bisector, toward the circle's centre. */
function dragPath(from: Point2D): Point2D[] {
  const length = Math.hypot(from.x, from.y);
  const inward = { x: -from.x / length, y: -from.y / length };
  return Array.from({ length: WARM_UP_FRAMES + FRAMES }, (_, frame) => {
    const along = 0.1 * (frame % 50) + 1;
    return { x: from.x + inward.x * along, y: from.y + inward.y * along };
  });
}

/** One frame of the drag: how long it took, how long the engine's preview took in it, and whether the heap shrank in it. */
interface Frame {
  readonly took: number;
  readonly engine: number;
  /** Used heap only grows while JavaScript allocates, so a drop means a collection ran during the frame. */
  readonly collected: boolean;
}

/** How a drag's frames arrive: back to back, as a flood of pointer events, or one per turn of the event loop. */
type Pacing = "back to back" | "one per turn";

/** The frames after warm-up as one report line. */
function summarise(
  { masters, scope }: MasterCase,
  pacing: Pacing,
  frames: readonly Frame[],
): string {
  const measured = frames.slice(WARM_UP_FRAMES);
  const times = measured.map((frame) => frame.took);
  const typical = median(times);
  const slow = measured.filter((frame) => frame.took > 2 * typical);
  const slowWithCollection = slow.filter((frame) => frame.collected).length;
  const quickWithCollection = measured.filter(
    (frame) => frame.took <= 2 * typical && frame.collected,
  ).length;
  return [
    `${scope} drag, ${masters} master${masters === 1 ? " " : "s"}, ${pacing}:`,
    `frame median ${typical.toFixed(2)} ms, worst ${Math.max(...times).toFixed(2)} ms,`,
    `worst of the first ${WARM_UP_FRAMES} ${Math.max(...frames.slice(0, WARM_UP_FRAMES).map((frame) => frame.took)).toFixed(2)} ms;`,
    `engine preview median ${median(measured.map((frame) => frame.engine)).toFixed(2)} ms,`,
    `worst ${Math.max(...measured.map((frame) => frame.engine)).toFixed(2)} ms;`,
    `${slow.length} frames over twice the median (${slowWithCollection} with a collection in them),`,
    `${quickWithCollection} other frames with a collection`,
  ].join(" ");
}

/** Drags the corner's dot along `path` in a fresh editor on `names`' masters, and returns every frame. */
async function dragFrames({ names, scope }: MasterCase, pacing: Pacing): Promise<Frame[]> {
  const editor = await startEditorWith({ axes: [WEIGHT], sources: sourcesOf(names) });
  try {
    editor.selectTool("select");
    let corner = null;
    for (const [index, name] of names.entries()) {
      await editor.clickSource(name);
      const drawn = await editor.draw({ contours: [square(5_000 + 50 * index)] });
      if (name === "Regular") corner = drawn.corner;
    }
    await editor.clickSource("Regular");
    if (!corner) throw new Error("the Regular master was not drawn");
    editor.setZoom(8);
    editor.select([corner]);

    const widget = editor.cornerWidget();
    if (!widget) throw new Error(`no corner widget with ${names.length} masters`);

    const path = dragPath(widget.position);
    const modifiers = { altKey: scope === "alt" };
    editor.pressAt(widget.position, modifiers);
    editor.moveHeldTo(path[0]!, modifiers);
    performance.clearMeasures("engine.preview");

    const frames: Frame[] = [];
    for (const to of path) {
      const heapBefore = getHeapStatistics().used_heap_size;
      const start = performance.now();
      editor.moveHeldTo(to, modifiers);
      const took = performance.now() - start;
      const heapAfter = getHeapStatistics().used_heap_size;
      const engine =
        performance.getEntriesByName("engine.preview", "measure").at(-1)?.duration ?? 0;
      performance.clearMeasures("engine.preview");
      frames.push({ took, engine, collected: heapAfter < heapBefore });
      if (pacing === "one per turn") await setImmediate();
    }

    const shown = editor.cornerWidget();
    await editor.releaseAt(path.at(-1)!, modifiers);
    expect(shown?.radius).toBeGreaterThan(0);
    return frames;
  } finally {
    await editor.close();
  }
}

describe.skipIf(!ENABLED)("a frame of dragging a corner's dot on 2000-point contours", () => {
  it("reports the frame time of plain drags on 1, 2 and 4 masters and Alt drags on 2 and 4", async () => {
    const rows: string[] = [];
    for (const pacing of ["one per turn", "back to back"] as const) {
      for (const drag of CASES) {
        rows.push(summarise(drag, pacing, await dragFrames(drag, pacing)));
      }
    }

    console.info(`\ncorner drag frame time, ${POINTS}-point contours\n${rows.join("\n")}\n`);
  }, 600_000);
});

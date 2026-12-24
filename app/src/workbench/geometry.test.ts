import { describe, expect, test } from "vitest";
import { edgeAt } from "./drag";
import { dragRatio, paneToward, rectsOf } from "./geometry";
import type { Pane } from "./layout";

const leaf = (id: number, name: string): Pane => ({ kind: "leaf", id, target: { kind: "terminal", id: name } });
const split = (dir: "row" | "column", a: Pane, b: Pane, ratio = 0.5): Pane => ({ kind: "split", dir, ratio, a, b });
/** [A | (B / C)] */
const tree = (ratio = 0.5) => split("row", leaf(1, "A"), split("column", leaf(2, "B"), leaf(3, "C"), ratio));

describe("geometry", () => {
  test("boxes follow the ratios and handles cover the whole divided box", () => {
    const { panes, handles } = rectsOf(split("row", leaf(1, "A"), split("column", leaf(2, "B"), leaf(3, "C")), 0.25));
    expect(panes.map((pane) => [pane.id, pane.key, pane.rect])).toEqual([
      [1, "terminal:A", { x: 0, y: 0, width: 0.25, height: 1 }],
      [2, "terminal:B", { x: 0.25, y: 0, width: 0.75, height: 0.5 }],
      [3, "terminal:C", { x: 0.25, y: 0.5, width: 0.75, height: 0.5 }],
    ]);
    expect(panes[0]!.target).toEqual({ kind: "terminal", id: "A" });
    expect(handles).toEqual([
      { path: [], dir: "row", ratio: 0.25, rect: { x: 0, y: 0, width: 1, height: 1 } },
      { path: ["b"], dir: "column", ratio: 0.5, rect: { x: 0.25, y: 0, width: 0.75, height: 1 } },
    ]);
  });

  test("the neighbour shares an edge and the longest stretch, else the upper or left one", () => {
    expect(paneToward(tree(), "terminal:A", "right")).toBe("terminal:B");
    expect(paneToward(tree(), "terminal:C", "left")).toBe("terminal:A");
    expect(paneToward(tree(), "terminal:B", "up")).toBeUndefined();
    expect(paneToward(tree(), "terminal:B", "down")).toBe("terminal:C");
    expect(paneToward(tree(), "terminal:C", "up")).toBe("terminal:B");
    expect(paneToward(tree(0.3), "terminal:A", "right")).toBe("terminal:C");
    expect(paneToward(tree(), "terminal:missing", "right")).toBeUndefined();
  });

  test("uneven ratios still count as touching and as equal", () => {
    // 0.15 + 0.85 * 0.7 and the like differ from their neighbours in the last bit.
    const inner = split("row", leaf(2, "B"), leaf(3, "C"), 0.7);
    const root = split("row", leaf(1, "A"), split("row", inner, leaf(4, "D"), 0.3), 0.15);
    expect(paneToward(root, "terminal:D", "left")).toBe("terminal:C");
    expect(paneToward(root, "terminal:C", "right")).toBe("terminal:D");
    const columns = split(
      "row",
      split("column", split("column", leaf(1, "A"), leaf(2, "B"), 0.3), leaf(3, "C"), 0.7),
      leaf(4, "D"),
    );
    expect(paneToward(columns, "terminal:D", "left")).toBe("terminal:B");
  });

  test("the nearest edge of a box, in proportion to its sides", () => {
    const box = { left: 1, top: 1, width: 4, height: 2 } as DOMRect;
    expect(edgeAt(box, 1.1, 2)).toBe("left");
    expect(edgeAt(box, 4.9, 2)).toBe("right");
    expect(edgeAt(box, 3, 1.1)).toBe("up");
    expect(edgeAt(box, 3, 2.9)).toBe("down");
    // 0.8 from the left and 0.6 from the top: nearer to the left for a box this wide.
    expect(edgeAt(box, 1.8, 1.6)).toBe("left");
  });
});

test("at 640 by 400 two panes each have room, and a drag keeps 240 by 120", () => {
  const leaf = (id: number) => ({ kind: "leaf", id, target: { kind: "run", id: `${id}` } }) as const;
  for (const dir of ["row", "column"] as const) {
    for (const { rect } of rectsOf({ kind: "split", dir, ratio: 0.5, a: leaf(1), b: leaf(2) }).panes) {
      expect(rect.width * 640).toBeGreaterThanOrEqual(240);
      expect(rect.height * 400).toBeGreaterThanOrEqual(120);
      expect((rect.x + rect.width) * 640).toBeLessThanOrEqual(640);
      expect((rect.y + rect.height) * 400).toBeLessThanOrEqual(400);
    }
  }
  expect(dragRatio(10, 640, 240)).toBe(0.375);
  expect(dragRatio(630, 640, 240)).toBe(0.625);
  expect(dragRatio(320, 640, 240)).toBe(0.5);
  // No room for both: only the ratio counts.
  expect(dragRatio(100, 400, 240)).toBe(0.25);
});

import { afterEach, expect, it, vi } from "vitest";
import { chunkAt } from "./rowPlace";

afterEach(() => vi.restoreAllMocks());

/** A row whose pieces of text have these heights, and how often the place of one was asked for. */
function rowOf(heights: number[]) {
  const row = document.createElement("article");
  const tops = new Map<Element, number>();
  let top = 0;
  for (const [index, height] of heights.entries()) {
    const chunk = document.createElement("div");
    chunk.dataset.chunk = String(index);
    chunk.dataset.height = String(height);
    tops.set(chunk, top);
    top += height;
    row.append(chunk);
  }
  const asked = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    return tops.get(this) ?? 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    return Number(this.dataset.height ?? 0);
  });
  return { row, asked };
}

it("finds the piece at a height, also beside pieces without one", () => {
  const { row } = rowOf([10, 0, 0, 20, 5, 0]);
  const at = (inside: number) => chunkAt(row, inside)?.dataset.chunk;
  expect([-5, 0, 9, 10, 29, 30, 34].map(at)).toEqual(["0", "0", "0", "3", "3", "4", "4"]);
  // Below the text.
  expect(at(35)).toBe("5");
  expect(chunkAt(rowOf([]).row, 0)).toBeUndefined();
});

it("looks_at_few_pieces_of_a_long_answer", () => {
  const { row, asked } = rowOf(Array.from({ length: 2400 }, () => 20));
  // The list follows the end: asked with every piece of text that comes.
  expect(chunkAt(row, 2390 * 20)?.dataset.chunk).toBe("2390");
  expect(asked.mock.calls.length).toBeLessThan(20);
});

import { afterEach, expect, it, vi } from "vitest";
import { chunkAt } from "./rowPlace";

afterEach(() => vi.restoreAllMocks());

/** A row whose pieces of text have these heights, `each` of them in a part, and how often a place was asked for. */
function rowOf(heights: number[], each = 50) {
  const row = document.createElement("article");
  const text = document.createElement("div");
  const tops = new Map<Element, number>();
  let top = 0;
  let part = text;
  for (const [index, height] of heights.entries()) {
    if (index % each === 0) {
      part = document.createElement("div");
      part.dataset.part = "";
      tops.set(part, top);
      text.append(part);
    }
    const chunk = document.createElement("div");
    chunk.dataset.chunk = String(index);
    chunk.dataset.height = String(height);
    part.dataset.height = String(Number(part.dataset.height ?? 0) + height);
    tops.set(chunk, top);
    top += height;
    part.append(chunk);
  }
  row.append(text);
  const asked = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    return tops.get(this) ?? 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    return Number(this.dataset.height ?? 0);
  });
  return { row, asked };
}

it("finds the piece at a height, also beside pieces without one", () => {
  for (const each of [50, 3, 2, 1]) {
    const { row } = rowOf([10, 0, 0, 20, 5, 0], each);
    const at = (inside: number) => chunkAt(row, inside)?.dataset.chunk;
    expect([-5, 0, 9, 10, 29, 30, 34].map(at)).toEqual(["0", "0", "0", "3", "3", "4", "4"]);
    // Below the text.
    expect(at(35)).toBe("5");
  }
  expect(chunkAt(rowOf([]).row, 0)).toBeUndefined();
});

it("looks_at_few_pieces_of_a_long_answer", () => {
  const { row, asked } = rowOf(Array.from({ length: 2400 }, () => 20));
  const searched = vi.spyOn(row, "querySelectorAll");
  // The list follows the end: asked with every piece of text that comes.
  expect(chunkAt(row, 2390 * 20)?.dataset.chunk).toBe("2390");
  expect(asked.mock.calls.length).toBeLessThan(20);
  expect(searched).not.toHaveBeenCalled();
});

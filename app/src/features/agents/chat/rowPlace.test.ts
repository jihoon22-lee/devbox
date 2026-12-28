import { afterEach, expect, it, vi } from "vitest";
import { beforePreviewChange, chunkAt } from "./rowPlace";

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

it.each([0, 47])("pins a line inside a replaced preview unless the reader has scrolled by %i", (delta) => {
  const log = document.createElement("div");
  log.setAttribute("role", "log");
  Object.defineProperties(log, { clientHeight: { value: 100 }, scrollHeight: { value: 900 } });
  log.scrollTop = 105;
  const { row } = rowOf([400]);
  document.body.append(log);
  log.append(row);
  try {
    const part = row.querySelector<HTMLElement>("[data-part]")!;
    const plain = part.firstElementChild as HTMLElement;
    plain.textContent = "ABC";
    plain.dataset.plainChunk = "";
    plain.dataset.chunkStarts = "0,1,2";
    Object.defineProperty(plain, "currentCSSZoom", { value: 2 });
    part.getBoundingClientRect = plain.getBoundingClientRect = () => new DOMRect(0, -70, 400, 800);
    const create = document.createRange.bind(document);
    vi.spyOn(document, "createRange").mockImplementation(() => {
      const range = create();
      range.getBoundingClientRect = () => new DOMRect(0, -70 + range.startOffset * 60, 1, 30);
      return range;
    });
    const restore = beforePreviewChange(part);
    const expanded = rowOf([90, 150, 160], 1).row.firstElementChild!;
    const next = expanded.querySelector<HTMLElement>('[data-chunk="1"]')!;
    Object.defineProperty(next, "currentCSSZoom", { value: 2 });
    next.getBoundingClientRect = () => new DOMRect(0, 110, 400, 300);
    part.replaceWith(...expanded.children);
    log.scrollTop += delta;
    restore!();
    expect(log.scrollTop).toBe(delta ? 105 + delta : 165);
  } finally {
    log.remove();
  }
});

it("also pins a real link chunk when the surrounding preview splits", () => {
  const { row } = rowOf([200, 300]);
  row.setAttribute("role", "log");
  Object.defineProperties(row, { clientHeight: { value: 120 }, scrollHeight: { value: 900 } });
  row.scrollTop = 240;
  document.body.append(row);
  try {
    const group = row.querySelector<HTMLElement>("[data-part]")!;
    group.dataset.previewGroup = "";
    group.getBoundingClientRect = () => new DOMRect(0, -240, 400, 500);
    const link = group.lastElementChild as HTMLElement;
    link.getBoundingClientRect = () => new DOMRect(0, -40, 400, 32);
    expect(beforePreviewChange(group)).toBeUndefined();
    link.getBoundingClientRect = () => new DOMRect(0, -40, 400, 300);
    const restore = beforePreviewChange(group);
    const expanded = rowOf([350, 300], 1).row.firstElementChild!;
    const rich = expanded.querySelector<HTMLElement>('[data-chunk="1"]')!;
    rich.getBoundingClientRect = () => new DOMRect(0, 110, 400, 300);
    group.replaceWith(...expanded.children);
    restore?.();
    expect(row.scrollTop).toBe(390);
  } finally {
    row.remove();
  }
});

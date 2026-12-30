import { Text as Doc } from "@codemirror/state";
import { expect, onTestFinished, test, vi } from "vitest";
import { dressCallouts } from "./dressCallouts";
import type { ReadBlock } from "./readMarks";
import { readWindow } from "./readWindow";
import { groupLines } from "./restingText";
import { readPlace, readPreviewPlace } from "./viewPlace";

test("reading a long window measures few resting sections and keeps the exact source line and height", () => {
  const viewport = document.body.appendChild(document.createElement("section"));
  const host = viewport.appendChild(document.createElement("div"));
  const doc = Doc.of(Array.from({ length: 903 * 2 }, (_, i) => `줄 ${i}`));
  let html = "";
  const parts = Array.from({ length: 903 }, (_, i) => {
    const start = html.length;
    const lines = [doc.line(i * 2 + 1), doc.line(i * 2 + 2)].map(({ from: at, text }) => ({ at, text }));
    for (const { at, text } of lines) html += `<span data-at="${at}"></span>\n<p>${text}</p>\n`;
    const groups = groupLines(lines, lines[1]!.at + lines[1]!.text.length + 1);
    return { at: lines[0]!.at, start, end: html.length, groups, height: 48 + (i % 9) * 4 };
  });
  const view = readWindow(host, { html, mermaid: [] }, parts, dressCallouts, () => {});
  const selection = document.getSelection()!;
  onTestFinished(() => {
    selection.removeAllRanges();
    view.stop();
    viewport.remove();
  });
  view.start();
  const selected = host.children[270]!.firstChild!;
  selection.setBaseAndExtent(selected, 2, selected, 0);
  let reads = 0;
  viewport.getBoundingClientRect = () => new DOMRect(0, 75, 400, 250);
  const place = (element: Element, top: number, height: number) => {
    element.getBoundingClientRect = () => {
      reads++;
      return new DOMRect(0, 75 + (top - viewport.scrollTop) * 1.25, 400, height * 1.25);
    };
  };
  // Moving the active window rewrites the same marks array.
  const siblings = vi.spyOn(Element.prototype, "nextElementSibling", "get");
  const marks = view.marks;
  for (const center of [451, 702]) {
    view.prepare(parts[center]!.at);
    expect(marks.filter((mark) => mark.resting)).toHaveLength(900);
    const tops: number[] = [];
    let y = 0;
    for (const [i, box] of [...host.children].entries()) {
      tops.push(y);
      const resting = box.hasAttribute("data-resting");
      const extra = box.hasAttribute("data-selection-end") ? 120 : 0;
      const height = resting ? parts[i]!.height + extra : 80;
      place(box, y, height);
      if (!resting) {
        place(box.children[0]!, y, 40);
        place(box.children[1]!, y + 40, 40);
      }
      y += height;
    }
    // Near the beginning, probing a resting run should stop well before its last sibling.
    for (const i of [1, 2, 33, 270]) {
      viewport.scrollTop = tops[i]!;
      siblings.mockClear();
      expect(readPlace(viewport, marks, doc)).toEqual({ pos: parts[i]!.at, y: 0 });
      expect.soft(siblings.mock.calls.length, `sibling reads at section ${i}`).toBeLessThanOrEqual(2 * i + 6);
    }
    // Without the reader's resting labels these marks use the ordinary linear search.
    const plain = marks.map(({ at, element }) => ({ at, element }));
    const edge = tops[center - 1]!;
    const offsets = [0, tops[270]! + 97, edge - 0.25, edge, tops[center]! + 47, tops[center + 2]!, y - 1, y];
    for (const offset of offsets) {
      viewport.scrollTop = offset;
      const expected = readPlace(viewport, plain, doc);
      reads = 0;
      expect(readPlace(viewport, marks, doc)).toEqual(expected);
      expect.soft(reads, `rectangles at ${offset}`).toBeLessThan(offset ? 50 : 4);
    }
    expect(selection.anchorNode).toBe(selected);
  }
});

test("a hidden section or an interruption in the flow cannot hide an earlier visible mark", () => {
  const viewport = document.createElement("section");
  const host = viewport.appendChild(document.createElement("div"));
  host.dataset.windowed = "";
  viewport.getBoundingClientRect = () => new DOMRect(0, 50, 400, 200);
  const doc = Doc.of(["가", "나", "다", "라", "마"]);
  const marks: ReadBlock[] = [1, 31, 0, 70, 100].map((top, i) => {
    const element = host.appendChild(document.createElement("div"));
    element.dataset.readingSection = String(i);
    element.dataset.resting = "";
    element.getBoundingClientRect = () => (top ? new DOMRect(0, top, 400, 30) : new DOMRect());
    return { at: doc.line(i + 1).from, element, resting: [] };
  });
  expect(readPlace(viewport, marks, doc)).toEqual({ pos: 2, y: -19 });
  marks[1]!.element.getBoundingClientRect = () => new DOMRect(0, 31, 400, 9);
  const tail = document.createElement("div");
  tail.getBoundingClientRect = () => new DOMRect(0, 40, 400, 20);
  marks[2]!.element.before(tail);
  expect(readPlace(viewport, marks, doc)).toEqual({ pos: 2, y: -19 });
  for (const { element } of marks) element.getBoundingClientRect = () => new DOMRect();
  expect(readPreviewPlace(viewport, marks, doc)).toBeUndefined();
  expect(readPlace(viewport, marks, doc)).toEqual({ pos: 0, y: 0 });
});

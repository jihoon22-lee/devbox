import { cleanup, render } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { inlineOffset } from "./markdown/inline";
import { Markdown } from "./markdown/Markdown";
import { read } from "./markdown/read";
import { insideOf } from "./rowPlace";
import { bindReading, lineInSource, sourceChunk, sourcePending, sourceTop } from "./sourcePlace";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function page(y: (node: Node, at: number) => number) {
  const doc = document.implementation.createHTMLDocument();
  const box = doc.body.appendChild(doc.createElement("div"));
  const row = box.appendChild(doc.createElement("div"));
  box.getBoundingClientRect = () => new DOMRect(0, 0, 540, 560);
  row.getBoundingClientRect = () => new DOMRect(0, 0, 540, 20_000);
  Object.defineProperty(row, "offsetHeight", { value: 20_000 });
  const create = doc.createRange.bind(doc);
  vi.spyOn(doc, "createRange").mockImplementation(() => {
    const range = create();
    range.getBoundingClientRect = () => new DOMRect(0, y(range.startContainer, range.startOffset), 10, 20);
    return range;
  });
  return { doc, box, row };
}

it("reads an exact source offset across selected extensions without splitting the emoji before it", () => {
  const { doc, box, row } = page((_, at) => at * 20 - 45);
  const part = row.appendChild(doc.createElement("span"));
  const head = doc.createTextNode("앞🚀\r\n");
  const rest = doc.createTextNode("더해진 글");
  part.append(head, rest);
  part.dataset.sourceStart = "340";
  part.dataset.sourceEnd = String(340 + head.length + rest.length);
  row.dataset.source = "";
  Object.defineProperty(doc, "caretPositionFromPoint", { value: () => ({ offsetNode: rest, offset: 2 }) });
  const line = lineInSource(box, row)!;
  expect(line).toEqual({ source: 340 + head.length + 2, offset: 5 });
  expect(sourceTop(box, line.source)).toBe(-5);
  expect(part.childNodes).toHaveLength(2);
});

it("finds the first visible line if the pointer initially hits the skipped span itself", () => {
  const { doc, box, row } = page((_, at) => Math.floor(at / 20) * 24 - 245);
  const part = row.appendChild(doc.createElement("span"));
  part.dataset.sourceStart = "100";
  part.dataset.sourceEnd = "16484";
  part.textContent = "a".repeat(16384);
  Object.defineProperty(doc, "caretPositionFromPoint", { value: () => ({ offsetNode: part, offset: 0 }) });
  expect(lineInSource(box, row)).toEqual({ source: 300, offset: 5 });
  expect(vi.mocked(doc.createRange).mock.calls.length).toBeLessThan(20);
});

it("reads a clipped source at the viewport edge but keeps the offset from the zoomed panel top", () => {
  const { doc, box, row } = page((_, at) => at * 20 - 203);
  Object.defineProperty(box, "currentCSSZoom", { value: 2 });
  box.getBoundingClientRect = () => new DOMRect(-80, -200, 1080, 1120);
  row.getBoundingClientRect = () => new DOMRect(-60, -203, 1040, 20_000);
  const part = row.appendChild(doc.createElement("span"));
  part.dataset.sourceStart = "100";
  part.dataset.sourceEnd = "120";
  part.textContent = "a".repeat(20);
  let hit: Node = part.firstChild!;
  const caret = vi.fn((x: number, y: number) => (x < 0 || y < 0 ? null : { offsetNode: hit, offset: 10 }));
  Object.defineProperty(doc, "caretPositionFromPoint", { value: caret });
  expect(lineInSource(box, row)).toEqual({ source: 110, offset: -98.5 });
  expect(caret).toHaveBeenCalledWith(1, 1);
  hit = part;
  expect(lineInSource(box, row)).toEqual({ source: 110, offset: -98.5 });
});

it("does not probe a hidden source or keep a hit in a different answer", () => {
  const { doc, box, row } = page(() => 0);
  const other = box.appendChild(doc.createElement("span"));
  other.dataset.sourceStart = "10";
  other.dataset.sourceEnd = "11";
  other.textContent = "x";
  const caret = vi.fn(() => ({ offsetNode: other.firstChild, offset: 0 }));
  Object.defineProperty(doc, "caretPositionFromPoint", { value: caret });
  box.getBoundingClientRect = () => new DOMRect(0, -600, 540, 560);
  expect(lineInSource(box, row)).toBeUndefined();
  box.getBoundingClientRect = () => new DOMRect(0, 0, 540, 560);
  row.getBoundingClientRect = () => new DOMRect(-600, 0, 540, 20_000);
  expect(lineInSource(box, row)).toBeUndefined();
  expect(caret).not.toHaveBeenCalled();
  row.getBoundingClientRect = () => new DOMRect(10, 0, 500, 20_000);
  expect(lineInSource(box, row)).toBeUndefined();
  expect(caret).toHaveBeenCalledWith(11, 1);
});

it("follows the actual item when adjacent items have different heights and numbers of characters", () => {
  const { doc, row } = page((node) => Number(node.parentElement?.dataset.y));
  const values = Array.from({ length: 154 }, (_, n) => `line ${n} ${"가".repeat(n % 21)}`);
  const text = values.map((row, n) => `${n + 1}. **${row}**`).join("\n");
  const reading = read(text, false);
  const source = text.indexOf("line 103 ");
  const index = sourceChunk(reading, source);
  expect(index).toBe(2);
  const root = row.appendChild(doc.createElement("div"));
  root.dataset.markdown = "";
  const off = bindReading(root, reading);
  const part = root.appendChild(doc.createElement("div"));
  part.dataset.part = "";
  const chunk = part.appendChild(doc.createElement("div"));
  chunk.dataset.chunk = String(index);
  const list = chunk.appendChild(doc.createElement("ol"));
  for (const [at, item] of values.slice(80, 120).entries()) {
    const li = list.appendChild(doc.createElement("li"));
    li.textContent = item;
    li.dataset.y = String(2000 + at * 30);
  }
  const target = list.children[23] as HTMLElement;
  expect(insideOf(row, { source, offset: 2 })).toBe(2692);
  target.dataset.y = "3197";
  expect(insideOf(row, { source, offset: 2 })).toBe(3199);
  off();
  expect(sourceTop(row, source)).toBeUndefined();
});

it("does not settle on the short loading placeholder before a saved source position can be measured", () => {
  const row = document.createElement("div");
  row.appendChild(document.createElement("div")).dataset.reading = "";
  expect(insideOf(row, { source: 100, offset: 2 })).toBeUndefined();
});

it("keeps an overflowing preview in view until its part can reveal the saved code line", () => {
  let y = 7200;
  const { doc, row } = page(() => y);
  const text = "word ".repeat(5400) + "\n\n~~~\n지점\n~~~";
  const reading = read(text, false);
  const source = text.indexOf("지점");
  const place = { source, offset: 3 };
  const root = row.appendChild(doc.createElement("div"));
  root.dataset.markdown = "";
  const off = bindReading(root, reading);
  const part = root.appendChild(doc.createElement("div"));
  part.dataset.pendingPart = "";
  const rect = new DOMRect(0, 100, 540, 2822);
  part.getBoundingClientRect = () => rect;
  const chunk = part.appendChild(doc.createElement("div"));
  chunk.dataset.chunk = String(sourceChunk(reading, source));
  chunk.dataset.plainChunk = "";
  chunk.textContent = "지점";
  expect(sourcePending(row, source)).toBe(true);
  const initial = insideOf(row, place);
  expect(initial).toBeGreaterThanOrEqual(rect.top);
  expect(initial).toBeLessThan(rect.bottom);
  y = 400;
  expect(insideOf(row, place)).toBe(403);

  // Some chunks already have their own controls while the rest of the part is a preview.
  delete chunk.dataset.plainChunk;
  const block = doc.createElement("div");
  block.appendChild(doc.createElement("pre")).textContent = "지점";
  chunk.replaceChildren(block);
  y = 7310;
  expect(insideOf(row, place)).toBeLessThan(rect.bottom);
  delete part.dataset.pendingPart;
  expect(sourcePending(row, source)).toBe(false);
  expect(insideOf(row, place)).toBe(7313);
  off();
});

const repeated = "word ".repeat(500);
it("attaches hidden delimiters to the adjacent text and checks the actual rendering before applying an offset", () => {
  const text = "**앞** `코드` &#x1f680; [라벨](https://example.org/secret) 끝";
  const visible = "앞 코드 🚀 라벨 (example.org) 끝";
  const block = read(text, false).blocks[0]!;
  if (block.kind !== "node") throw new Error("expected one paragraph");
  const find = (word: string, extra = 0, rendered = visible) =>
    inlineOffset(block.node, block.text, block.refs, text.indexOf(word) + extra, rendered);
  expect(find("**", 1)).toBe(0);
  expect(find("코드", 1)).toBe(visible.indexOf("드"));
  expect(find("1f680")).toBe(visible.indexOf("🚀"));
  expect(find("라벨", 1)).toBe(visible.indexOf("벨"));
  expect(find("secret")).toBe(visible.indexOf(")"));
  expect(find("끝")).toBe(visible.indexOf("끝"));
  expect(find("끝", 0, "another paragraph")).toBe(0);
});

it.each([
  ["**앞** ", "앞 ", " **뒤**", " 뒤"],
  ["`앞` ", "앞 ", " `뒤`", " 뒤"],
  ["[앞](https://example.org/word) ", "앞 (example.org) ", " **뒤**", " 뒤"],
  ["~~취소~~ &amp; ", "취소 & ", " [뒤](https://example.net)", " 뒤 (example.net)"],
  ["**word ", "word ", " word**", " word"],
])("keeps the exact occurrence of repeated words beside %s", (prefix, shown, suffix, rest) => {
  const { doc, row } = page((_, at) => at);
  const text = prefix + repeated + "지점" + suffix;
  const reading = read(text, false);
  const root = row.appendChild(doc.createElement("div"));
  root.dataset.markdown = "";
  const part = root.appendChild(doc.createElement("div"));
  const box = part.appendChild(doc.createElement("div"));
  box.dataset.chunk = "0";
  const paragraph = box.appendChild(doc.createElement("p"));
  paragraph.textContent = shown + repeated + "지점" + rest;
  const off = bindReading(root, reading);
  for (const n of [0, 3, 500, repeated.length - 9, repeated.length]) {
    expect(sourceTop(row, prefix.length + n)).toBe(shown.length + n);
  }
  off();
});

it("uses the neighbouring visible glyph for a trimmed heading marker", () => {
  const visible = repeated + "끝";
  const text = "## " + visible + " ##";
  const block = read(text, false).blocks[0]!;
  if (block.kind !== "node") throw new Error("expected one heading");
  expect(inlineOffset(block.node, block.text, block.refs, 1, visible)).toBe(0);
  expect(inlineOffset(block.node, block.text, block.refs, text.length - 1, visible)).toBe(visible.length - 1);
});

const task = "- [x] **앞** [문서](https://example.org) ";
const lines = (prefix: string) =>
  Array.from({ length: 25 }, (_, i) => prefix + (i === 17 ? "지점" : `line ${i}`)).join("\n");
it.each([
  ["quote", "> **앞** " + repeated + "지점"],
  ["task", task + repeated + "지점"],
  ["task with child", task + repeated + "지점\n  - 아래\n\n  다음 문단"],
  ["nested item", task + "부모 글\n  - **아래** " + repeated + "지점\n\n  다음 문단"],
  ["paragraph after task", task + "부모 글\n  - 아래\n\n  **다음** " + repeated + "지점"],
  ["indented code", lines("    ")],
  ["fenced code in a quote", "> ~~~\n" + lines("> ") + "\n> ~~~"],
  ["fenced code in a list", "- 앞\n\n  ~~~\n" + lines("  ") + "\n  ~~~"],
])("uses the rendered target character inside a %s", (_, text) => {
  const { container } = render(createElement(Markdown, { text, open: true, keep: "7:answer" }));
  const create = document.createRange.bind(document);
  vi.spyOn(document, "createRange").mockImplementation(() => {
    const range = create();
    range.getBoundingClientRect = () => {
      const found = range.startContainer.textContent?.startsWith("지점", range.startOffset);
      return new DOMRect(0, found ? 310 : 0, 10, 20);
    };
    return range;
  });
  expect(sourceTop(container, text.indexOf("지점"))).toBe(310);
});

it("distinguishes a literal link label from the identical hidden URL", () => {
  const url = "https://example.org/" + "middle-".repeat(180) + "tail";
  const text = `[${url}](${url})`;
  const block = read(text, false).blocks[0]!;
  if (block.kind !== "node") throw new Error("expected one paragraph");
  for (const at of [0, 2, 570, url.length - 1]) {
    expect(inlineOffset(block.node, block.text, block.refs, text.indexOf(url) + at, url)).toBe(at);
    expect(inlineOffset(block.node, block.text, block.refs, text.lastIndexOf(url) + at, url)).toBe(url.length - 1);
  }
});

it.each([24, 44])(
  "restores the final newline and closing fence at the last visible code character (%s lines)",
  (count) => {
    const lines = Array.from({ length: count }, (_, i) => `line ${i}`);
    const text = "~~~\n" + lines.join("\n") + "\n~~~";
    const { container } = render(createElement(Markdown, { text, open: false, keep: `8:code-${count}` }));
    const pre = container.querySelector("pre")!;
    const visible = lines.slice(0, 30).join("\n");
    expect(pre.textContent).toBe(visible);
    const create = document.createRange.bind(document);
    vi.spyOn(document, "createRange").mockImplementation(() => {
      const range = create();
      range.getBoundingClientRect = () =>
        new DOMRect(0, pre.contains(range.startContainer) ? range.startOffset + 1 : 0, 10, 20);
      return range;
    });
    const end = text.lastIndexOf("~~~");
    for (const at of [end - 1, end, end + 2]) expect(sourceTop(container, at)).toBe(visible.length);
    expect(pre.textContent).toBe(visible);
  },
);

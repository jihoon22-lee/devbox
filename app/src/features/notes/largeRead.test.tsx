import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RenderedPreview } from "./RenderedPreview";
import { pickedBlocks, type ReadBlock } from "./readMarks";
import { sections } from "./readSections";
import { linesOf } from "./viewPlace";

const count = 300;
const mark = (at: number) => `<span data-at="${at}"></span>\n`;
const body = Array.from({ length: count }, (_, i) => [
  mark(i * 1000),
  `<h2>절 ${i}</h2>\n`,
  mark(i * 1000 + 100),
  `<p>${"내용".repeat(200)} <a href="p.md">링크</a></p>\n`,
  mark(i * 1000 + 600),
  `<ul><li><span data-task="${i * 1000 + 602}:0"></span>할 일</li></ul>\n`,
  mark(i * 1000 + 700),
  `<table><tbody><tr><td>값 ${i}</td></tr></tbody></table>\n`,
  mark(i * 1000 + 800),
  `<p><img src="https://example.invalid/${i}"></p>\n`,
])
  .flat()
  .join("");
afterEach(cleanup);

test("a nested source mark among ordinary sections keeps its own selection boundary", () => {
  const nested = mark(280700) + "<table><tbody><tr><td>" + mark(280705) + "inside</td></tr></tbody></table>";
  const html = body.replace(mark(280700), nested);
  expect(sections({ html, mermaid: [] }) === null).toBe(true);
});

test("a large reader materializes the requested section and frees off-screen bodies", () => {
  const onTask = vi.fn(() => true);
  let blocks: ReadBlock[] = [];
  let show: ((at: number) => void) | undefined;
  const onDrawn = (now: ReadBlock[], prepare?: (at: number) => void) => {
    blocks = now;
    show = prepare;
  };
  const view = render(
    <RenderedPreview result={{ html: body, mermaid: [] }} onTask={onTask} callouts onDrawn={onDrawn} tabIndex={0} />,
  );
  const root = view.container;
  const tables = () => root.querySelectorAll("table");
  expect(root.querySelectorAll("h2")).toHaveLength(count);
  expect(root.querySelector("input")).toBeEnabled();
  expect(tables().length).toBeLessThan(count / 2);
  expect(show).toBeDefined();
  const goto = (index: number) => act(() => show!(index * 1000 + 702));
  goto(count - 1);
  expect(root.querySelectorAll("h2")).toHaveLength(count);
  expect(tables().item(tables().length - 1)).toHaveTextContent("값 299");
  expect(blocks.some((b) => b.at === 299700 && b.element.isConnected)).toBe(true);
  expect(root.querySelector("img")).toBeNull();
  expect(root.querySelector("a[href]")).toBeNull();
  const box = root.querySelector<HTMLInputElement>('input[data-task="299602"]')!;
  fireEvent.click(box);
  expect(onTask).toHaveBeenCalledWith(299602, true);
  goto(0);
  expect(box.isConnected).toBe(false);
  goto(count - 1);
  expect(root.querySelector('input[data-task="299602"]')).toBeChecked();
  const focused = root.querySelector<HTMLInputElement>('input[data-task="299602"]')!;
  focused.focus();
  goto(0);
  expect(focused).toHaveFocus();
  focused.blur();
  goto(90);
  expect(focused.isConnected).toBe(false);
  view.unmount();
  expect(root.childNodes.length).toBe(0);
});

test("a nested HTML region is never cut at an inner source mark", () => {
  const view = render(
    <RenderedPreview result={{ html: "<blockquote>" + body + "</blockquote>", mermaid: [] }} callouts tabIndex={0} />,
  );
  expect(view.container.querySelectorAll("blockquote")).toHaveLength(1);
  expect(view.container.querySelectorAll("blockquote h2")).toHaveLength(count);
  expect(view.container.querySelector("img")).toBeNull();
});

test("off-screen paragraphs keep their text and selection resolves to the original source", () => {
  const paragraphs = Array.from({ length: 400 }, (_, i) => `줄 ${i} & **${"나".repeat(250)}**`);
  const doc = linesOf(paragraphs.join("\n\n"));
  const html = paragraphs
    .map(
      (line, i) => mark(doc.line(i * 2 + 1).from) + "<p>" + line.replace("&", "&amp;").replaceAll("**", "") + "</p>\n",
    )
    .join("");
  let blocks: ReadBlock[] = [];
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      onDrawn={(rows) => {
        blocks = rows;
      }}
    />,
  );
  const root = view.container;
  expect(root.querySelector("[data-resting]")).not.toBeNull();
  expect(root.querySelectorAll('[data-resting][tabindex="0"]')).toHaveLength(0);
  const selection = window.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(root);
  selection.removeAllRanges();
  selection.addRange(range);
  expect(pickedBlocks(root, blocks, doc).length).toBe(doc.length);
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null;
  const word = "줄 399 &";
  while ((node = walk.nextNode()) && !node.textContent?.includes(word));
  expect(node).toBeTruthy();
  const first = node!.textContent!.indexOf(word);
  range.setStart(node!, first);
  range.setEnd(node!, first + word.length);
  expect(pickedBlocks(root, blocks, doc)).toBe(paragraphs.at(-1));
  selection.removeAllRanges();
});

test("only resting sections with potential controls enter keyboard navigation", () => {
  const html = Array.from({ length: 360 }, (_, i) => {
    if (i === 315) return mark(i * 500) + "<blockquote>\n<p>[!NOTE]- 제목\n내용</p>\n</blockquote>";
    const extra =
      i === 100 ? '<a href="local.md">다음 노트</a>' : i === 202 ? '<span data-task="10000:0"></span>할 일' : "";
    return mark(i * 500) + "<p>" + "평문".repeat(160) + extra + "</p>";
  }).join("");
  const view = render(<RenderedPreview result={{ html, mermaid: [] }} callouts onTask={() => true} />);
  const stops = view.container.querySelectorAll<HTMLElement>('[data-resting][tabindex="0"]');
  expect(stops).toHaveLength(3);
  stops[0]!.focus();
  expect(document.activeElement?.tagName).toBe("A");
  stops[1]!.focus();
  expect(document.activeElement?.tagName).toBe("INPUT");
  stops[2]!.focus();
  expect(document.activeElement).toHaveAttribute("aria-label", "펴기");
});

test("backward focus expands a resting section and reaches its last available control", () => {
  const view = render(<RenderedPreview result={{ html: body, mermaid: [] }} callouts onTask={() => true} />);
  const resting = view.container.querySelectorAll<HTMLElement>("[data-resting]");
  const section = resting[1]!;
  fireEvent.focusIn(section, { relatedTarget: resting[2]! });
  const controls = section.querySelectorAll("input[data-task]");
  expect(controls.length).toBeGreaterThan(0);
  expect(controls[controls.length - 1]).toHaveFocus();
});

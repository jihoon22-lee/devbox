import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { insideOf, placeInChunk } from "../rowPlace";
import * as blocks from "./Blocks";
import { ReadingPlace } from "./deferredParts";
import * as highlight from "./highlight";
import { Markdown } from "./Markdown";

const watched = new Map<Element, IntersectionObserverCallback>();

beforeEach(() => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(private readonly callback: IntersectionObserverCallback) {}
      observe(part: Element) {
        watched.set(part, this.callback);
      }
      unobserve(part: Element) {
        watched.delete(part);
      }
      disconnect() {
        for (const [part, callback] of watched) if (callback === this.callback) watched.delete(part);
      }
    },
  );
});

afterEach(() => {
  getSelection()!.removeAllRanges();
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  expect(watched.size).toBe(0);
});

function show(part: Element, visible: boolean, height = 2016) {
  const entry = { target: part, isIntersecting: visible, boundingClientRect: { height } } as IntersectionObserverEntry;
  act(() => watched.get(part)!([entry], {} as IntersectionObserver));
}

const list = Array.from({ length: 2400 }, (_, n) => `${n + 1}. item ${n} ${"단어 ".repeat(9)}\n`).join("");
const mixed = Array.from(
  { length: 300 },
  (_, n) =>
    `## 제목 ${n}\n\n${"body ".repeat(40)}\n\n- one\n- two\n\n| a | b |\n|---|---|\n| ${n} | 2 |\n\n~~~\nx = ${n};\n~~~\n\n`,
).join("");

it.each([true, false])("draws only the near list groups and preserves their measured height (open=%s)", (open) => {
  const { container, unmount } = render(<Markdown text={list} open={open} keep="15:answer" />);
  const count = () => container.querySelectorAll("li").length;
  expect(count()).toBeLessThanOrEqual(240);
  expect(container.textContent?.includes("item 0 ")).toBe(true);
  expect(container.textContent?.includes("item 2399 ")).toBe(true);
  const first = container.querySelector<HTMLElement>("[data-part]")!;
  show(first, true);
  expect(first.querySelector("ol")?.start).toBe(1);
  expect(count()).toBeLessThanOrEqual(360);
  show(first, false, 2819);
  expect(first.querySelector("ol")).toBeNull();
  expect(first.style.height).toBe("2819px");
  show(first, true);
  expect(first.style.height).toBe("");
  expect(first.querySelector("li")?.textContent).toContain("item 0 ");
  unmount();
});

it("restores the saved chunk, pins selection and releases it when the selection moves", () => {
  const { container } = render(
    <ReadingPlace.Provider value={{ position: 8, chunk: 31, offset: 40, last: 8, atMs: 1 }}>
      <Markdown text={list} open keep="8:answer" />
    </ReadingPlace.Provider>,
  );
  expect(container.querySelector('[data-chunk="31"] ol')?.getAttribute("start")).toBe("1241");
  const first = container.querySelector("[data-part]")!;
  show(first, true);
  const text = first.querySelector("p")!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(text, 0, text, 6);
  show(first, false);
  expect(selection.anchorNode).toBe(text);
  expect(selection.toString()).toBe("item 0");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first.querySelector("ol")).toBeNull();
});

it.each([0.9, 1.5])("retains the layout height of a hidden part at zoom %s", (zoom) => {
  const { container } = render(<Markdown text={list} open keep="15:answer" />);
  const part = container.querySelector<HTMLElement>("[data-part]")!;
  Object.defineProperty(part, "currentCSSZoom", { value: zoom });
  show(part, true);
  show(part, false, 2400 * zoom);
  expect(part.style.height).toBe("2400px");
});

it.each([true, false])("keeps the selected text between two distant endpoints (formatted=%s)", (formatted) => {
  const { container } = render(<Markdown text={mixed} open={false} keep="15:answer" />);
  const [first, middle, last] = container.querySelectorAll("[data-part]");
  show(middle!, formatted);
  const selection = getSelection()!;
  selection.setBaseAndExtent(first!.querySelector("h4")!.firstChild!, 0, last!.querySelector("h4")!.firstChild!, 1);
  const before = selection.toString();
  show(middle!, !formatted);
  expect(Boolean(middle!.querySelector("table"))).toBe(formatted);
  expect(selection.toString()).toBe(before);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(Boolean(middle!.querySelector("table"))).toBe(!formatted);
});

it("keeps headings, paths and links in order without mounting distant tables or code controls", () => {
  const text = "[first](https://first.example)\n\nsrc/a.ts\n\n" + mixed + "[last](https://last.example)";
  const { container } = render(<Markdown text={text} open keep="9:answer" onPath={() => {}} />);
  expect(container.querySelectorAll("table").length).toBeLessThan(30);
  expect(container.querySelectorAll("pre").length).toBeLessThan(30);
  expect(container.querySelectorAll("*").length).toBeLessThan(1800);
  expect([...container.querySelectorAll("h4")].map((heading) => heading.textContent)).toEqual(
    Array.from({ length: 300 }, (_, n) => `제목 ${n}`),
  );
  expect([...container.querySelectorAll("a")].map((link) => link.title)).toEqual([
    "https://first.example",
    "https://last.example",
  ]);
  expect(container.textContent).toContain("x = 114;");
  const part = container.querySelector("[data-part]")!;
  show(part, true);
  const path = part.querySelector<HTMLButtonElement>("button[data-selectable]")!;
  path.focus();
  show(part, false);
  expect(document.activeElement).toBe(path);
  expect(part.querySelector("table")).not.toBeNull();
  act(() => path.blur());
  expect(part.querySelector("table")).toBeNull();
});

it("does not run the rich text renderer for each offscreen heading on a return", () => {
  const text = mixed.replace("## 제목 0", "## **제목** 0");
  const renderAnswer = () => render(<Markdown text={text} open keep="10:answer" />);
  renderAnswer().unmount();
  const rich = vi.spyOn(blocks, "drawChunk");
  const { container } = renderAnswer();
  expect(container.querySelector("h4")?.textContent).toBe("제목 0");
  expect(container.querySelectorAll("h4").length).toBe(300);
  expect(rich.mock.calls.length).toBeLessThanOrEqual(50);
});

it("keeps all code searchable but limits highlighted tokens to visible line groups", async () => {
  const parse = vi.spyOn(highlight, "parseCode");
  const code = Array.from({ length: 600 }, (_, i) => `let item${i} = ${i};`).join("\n");
  const { container } = render(<Markdown text={"~~~ts\n" + code} open keep="11:answer" />);
  await waitFor(() => expect(parse).toHaveBeenCalled());
  const pre = container.querySelector("pre")!;
  expect(pre.textContent).toBe(code);
  expect(pre.querySelectorAll(".tok-keyword").length).toBeLessThanOrEqual(100);
  const first = pre.firstElementChild!;
  show(first, true);
  const token = first.querySelector(".tok-keyword")!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(token, 0, token, 3);
  show(first, false);
  expect(selection.toString()).toBe("let");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first.querySelector(".tok-keyword")).toBeNull();
  expect(pre.textContent).toBe(code);
});

it("reuses code line boundaries and highlighting when a cached answer returns", async () => {
  const code = Array.from({ length: 600 }, (_, i) => `let v${i} = ${i};`).join("\n");
  const text = "x".repeat(66_000) + "\n\n~~~ts\n" + code;
  const answer = () => render(<Markdown text={text} open keep="12:answer" />);
  const parse = vi.spyOn(highlight, "parseCode");
  const first = answer();
  await waitFor(() => expect(parse).toHaveBeenCalled());
  first.unmount();
  parse.mockClear();
  const next = answer();
  await waitFor(() => expect(watched.has(next.container.querySelector("pre")!.firstElementChild!)).toBe(true));
  expect(next.container.querySelector("pre")!.textContent).toBe(code);
  expect(parse).not.toHaveBeenCalled();
});

it("keeps the browser's find selection until its highlighted words are released", () => {
  const { container } = render(<Markdown text={list} open keep="16:answer" />);
  const first = container.querySelector("[data-part]")!;
  const text = first.firstElementChild!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(text, 0, text, 6);
  show(first, true);
  expect(selection.anchorNode).toBe(text);
  expect(selection.toString()).toBe("item 0");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first.querySelector("li")?.textContent).toContain("item 0 ");
});

it("preserves a pressed paragraph while crossing the threshold and a focused copy control off screen", () => {
  const head = "read here\n\n~~~\nfirst\n~~~\n\n";
  const answer = (text: string) => <Markdown text={text} open keep="17:answer" />;
  const { container, rerender } = render(answer(head));
  const first = container.querySelector("[data-part]")!;
  const paragraph = first.querySelector("p")!;
  rerender(answer(head + mixed));
  fireEvent.pointerDown(paragraph);
  show(first, false);
  expect(paragraph.isConnected).toBe(true);
  fireEvent.pointerUp(document);
  expect(paragraph.isConnected).toBe(false);
  show(first, true);
  const copy = first.querySelector("button")!;
  copy.focus();
  show(first, false);
  expect(document.activeElement).toBe(copy);
  act(() => copy.blur());
  expect(copy.isConnected).toBe(false);
});

it("also windows answers made of many very short lines and releases an interrupted pointer", () => {
  const text = "- x\n".repeat(2400);
  const { container } = render(<Markdown text={text} open keep="18:answer" />);
  const first = container.querySelector("[data-part]")!;
  expect(container.querySelectorAll("li").length).toBeLessThanOrEqual(240);
  show(first, true);
  const paragraph = first.querySelector("p")!;
  fireEvent.pointerDown(paragraph);
  show(first, false);
  expect(paragraph.isConnected).toBe(true);
  fireEvent.blur(window);
  expect(paragraph.isConnected).toBe(false);
});

it("keeps selected code when an append first enables line virtualization", async () => {
  const code = (n: number) => Array.from({ length: n }, (_, i) => `let v${i} = ${i};`).join("\n");
  const answer = (n: number) => <Markdown text={"~~~ts\n" + code(n)} open keep="19:answer" />;
  const { container, rerender } = render(answer(199));
  await waitFor(() => expect(container.querySelector(".tok-keyword")).not.toBeNull());
  const pre = container.querySelector("pre")!;
  const first = pre.firstElementChild!;
  const anchor = first.querySelector(".tok-keyword")!.firstChild!;
  const end = pre.children[1]!.querySelector(".tok-keyword")!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(anchor, 0, end, 3);
  const copied = code(50) + "\nlet";
  expect(selection.toString()).toBe(copied);
  rerender(answer(201));
  expect(selection.anchorNode === anchor).toBe(true);
  expect(selection.focusNode === end).toBe(true);
  expect(selection.toString()).toBe(copied);
  show(first, false);
  expect(selection.anchorNode === anchor).toBe(true);
  expect(selection.toString()).toBe(copied);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first.querySelector(".tok-keyword")).toBeNull();
});

it.each([1, 0.9, 1.5])("saves and restores the 100th line of a pending list at zoom %s", (zoom) => {
  const { container } = render(<Markdown text={list} open keep="20:answer" />);
  const first = container.querySelector<HTMLElement>('[data-chunk="0"]')!;
  Object.defineProperties(first, { offsetHeight: { value: 2400 }, currentCSSZoom: { value: zoom } });
  const create = document.createRange.bind(document);
  vi.spyOn(document, "createRange").mockImplementation(() => {
    const range = create();
    range.getBoundingClientRect = () => {
      const before = range.startContainer.textContent!.slice(0, range.startOffset);
      return new DOMRect(0, (before.split("\n").length - 1) * 20 * zoom, 5, 20);
    };
    return range;
  });
  const inside = 99 * 20 + 6;
  const expected = { chunk: 2, offset: 19 * 20 + 6 };
  expect(insideOf(container, expected)).toBe(inside);
  expect(placeInChunk(first, inside)).toEqual(expected);
  show(first.parentElement!, true);
  const chunk = container.querySelector<HTMLElement>('[data-chunk="2"]')!;
  Object.defineProperties(chunk, { offsetTop: { value: 1600 }, offsetHeight: { value: 800 } });
  expect(insideOf(container, expected)).toBe(inside);
});

it("resumes keyboard navigation at the first and last copy controls of an offscreen code group", () => {
  const { container } = render(
    <>
      <button type="button" id="before">
        before
      </button>
      <Markdown text={mixed} open={false} keep="21:answer" />
      <button type="button" id="after">
        after
      </button>
    </>,
  );
  const part = container.querySelector("[data-part]")!;
  const focus = (button: HTMLButtonElement | null) => {
    expect(button).not.toBeNull();
    act(() => button!.focus());
  };
  focus(container.querySelector("#before"));
  focus(part.querySelector("button"));
  expect(document.activeElement?.textContent).toBe("복사");
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe("x = 0;");
  show(part, false);
  focus(container.querySelector("#after"));
  expect(part.querySelector("pre")).toBeNull();
  focus(part.querySelector("button"));
  expect(document.activeElement?.textContent).toBe("복사");
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")).toBe(
    [...part.querySelectorAll("pre")].at(-1),
  );
});

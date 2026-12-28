import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { OpenedContext, rememberReading } from "../opened";
import { insideOf, placeInChunk } from "../rowPlace";
import { sourceTop } from "../sourcePlace";
import * as blocks from "./Blocks";
import { ReadingPlace } from "./deferredParts";
import * as highlight from "./highlight";
import { Markdown } from "./Markdown";
import { pendingChunks } from "./pendingChunks";
import * as plain from "./plain";
import { read } from "./read";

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
  vi.useRealTimers();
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

// A returning conversation already owns this parse. Its next append is a short paragraph.
function reopen() {
  const task = new Map<string, unknown>();
  const text = Array.from({ length: 768 }, (_, n) => {
    const title = "#".repeat(1 + (n % 4));
    const body = n === 422 ? "[링크](https://example.org) src/test.ts" : "본문";
    return `${title} **제목** ${n}\n\n${body} ${n}\n\n| 이름 |\n|---|\n| 값 ${n} |\n\n~~~\nx = ${n};\n~~~\n\n`;
  }).join("");
  const reading = read(text, true);
  const chunk = reading.chunks.findIndex(([block]) => block?.kind === "code" && block.code === "x = 255;");
  rememberReading(task, "27:answer", reading);
  vi.useFakeTimers();
  const result = render(
    <OpenedContext.Provider value={task}>
      <ReadingPlace.Provider value={{ position: 27, chunk, offset: 3, last: 27, atMs: 1 }}>
        <Markdown text={text + "**마지막**"} open keep="27:answer" onPath={() => {}} />
      </ReadingPlace.Provider>
    </OpenedContext.Provider>,
  );
  return { ...result, text };
}

it("restores distant headings in batches with all text, the saved code, links and the rich tail already available", () => {
  const { container } = reopen();
  const headings = () => [...container.querySelectorAll("h3,h4,h5,h6")];
  expect(container.querySelector("p:last-child strong")?.textContent).toBe("마지막");
  // A short last part starts in the middle of a section. Its heading is in the preceding part.
  expect(container.querySelector('[data-chunk="2298"] strong')?.textContent).toBe("제목");
  expect([...container.querySelectorAll("pre")].some((el) => el.textContent === "x = 255;")).toBe(true);
  expect(container.querySelector("a")?.title).toBe("https://example.org");
  expect(container.querySelector("button[data-selectable]")?.textContent).toContain("src/test.ts");
  const words = container.textContent!;
  for (const n of [0, 65, 331, 575, 767]) {
    expect(words).toContain(`제목 ${n}`);
    expect(words).toContain(`본문 ${n}`);
    expect(words).toContain(`값 ${n}`);
    expect(words).toContain(`x = ${n};`);
  }
  const initial = headings().length;
  expect(initial).toBeLessThan(150);
  const selection = getSelection()!;
  selection.selectAllChildren(container);
  act(() => {
    vi.runAllTimers();
  });
  expect(headings().length).toBe(initial);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  // Releasing a whole-row selection must not commit every delayed heading at once.
  expect(headings().length).toBe(initial);
  for (let i = 0; i < 8 && headings().length === initial; i++)
    act(() => {
      vi.advanceTimersToNextFrame();
    });
  expect(headings().length).toBeGreaterThan(initial);
  expect(headings().length).toBeLessThan(768);
  act(() => {
    vi.runAllTimers();
  });
  expect(headings().map((el) => [el.tagName, el.textContent])).toEqual(
    Array.from({ length: 768 }, (_, n) => [`H${3 + (n % 4)}`, `제목 ${n}`]),
  );
});

it("keeps a selected run stable while a nearby part and keyboard target take priority", () => {
  const { container } = reopen();
  const [first, next, other] = container.querySelectorAll<HTMLElement>("[data-compact]");
  const run = first!.firstChild as Text;
  const start = run.data.indexOf("제목 1\n본문 1");
  expect(start).toBeGreaterThan(0);
  expect(first!.dataset.chunkStarts?.split(",")[3]).toBe(String(start));
  const code = other!.textContent!.match(/x = \d+;/)?.[0];
  act(() => {
    other!.querySelector("button")!.focus();
  });
  const focused = document.activeElement;
  expect(focused?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe(code);
  const selection = getSelection()!;
  selection.setBaseAndExtent(run, start, run, start + 4);
  show(first!.parentElement!, true);
  const nearby = next!.parentElement!;
  show(nearby, true);
  expect(nearby.querySelector("table")).not.toBeNull();
  act(() => {
    vi.runAllTimers();
  });
  expect(document.activeElement === focused).toBe(true);
  expect(selection.anchorNode === run).toBe(true);
  expect(selection.toString()).toBe("제목 1");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(run.isConnected).toBe(false);
  expect(container.querySelector('[data-chunk="0"] strong')?.textContent).toBe("제목");
});

it("keeps a selection begun as soon as an idle restoration returns", () => {
  const { container } = reopen();
  const idle = vi.fn((_work: IdleRequestCallback) => 28);
  vi.stubGlobal("requestIdleCallback", idle);
  vi.stubGlobal("cancelIdleCallback", vi.fn());
  act(() => {
    vi.advanceTimersToNextFrame();
  });
  const first = container.querySelector<HTMLElement>("[data-compact]")!;
  const selection = getSelection()!;
  let selected: Node | null = null;
  act(() => {
    idle.mock.calls[0]![0]({ didTimeout: false, timeRemaining: () => 8 });
    // Native Find can select the text the browser still displays before React commits a transition.
    selected = document.createTreeWalker(first, NodeFilter.SHOW_TEXT).nextNode()!;
    selection.setBaseAndExtent(selected, 0, selected, 4);
    fireEvent(document, new Event("selectionchange"));
  });
  expect(selection.toString()).toBe("제목 0");
  expect(selection.anchorNode === selected).toBe(true);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  vi.stubGlobal("requestIdleCallback", undefined);
  act(() => {
    vi.runAllTimers();
  });
  expect(first.querySelector("h3")?.textContent).toBe("제목 0");
});

it("locates a paragraph after a distant heading before and after restoring the outline", () => {
  const { container, text } = reopen();
  const create = document.createRange.bind(document);
  vi.spyOn(document, "createRange").mockImplementation(() => {
    const range = create();
    range.getBoundingClientRect = () => {
      const found = range.startContainer.textContent?.startsWith("본문 11", range.startOffset);
      return new DOMRect(0, found ? 245 : 0, 10, 18);
    };
    return range;
  });
  const source = text.indexOf("본문 11\n");
  expect(sourceTop(container, source)).toBe(245);
  act(() => {
    vi.runAllTimers();
  });
  expect(sourceTop(container, source)).toBe(245);
});

it("does not undo a keyboard entry between frames and cancels the pending idle callback on exit", () => {
  const { container, unmount } = reopen();
  const idle = vi.fn((_work: IdleRequestCallback) => 28);
  const cancel = vi.fn();
  vi.stubGlobal("requestIdleCallback", idle);
  vi.stubGlobal("cancelIdleCallback", cancel);
  act(() => {
    vi.advanceTimersToNextFrame();
  });
  expect(idle).toHaveBeenCalledTimes(1);
  const first = container.querySelector<HTMLButtonElement>("[data-compact] button")!;
  act(() => first.focus());
  const copy = document.activeElement as HTMLButtonElement;
  expect(copy.textContent).toBe("복사");
  act(() => idle.mock.calls[0]![0]({ didTimeout: false, timeRemaining: () => 8 }));
  act(() => copy.blur());
  expect(copy.isConnected).toBe(true);
  act(() => {
    vi.advanceTimersToNextFrame();
  });
  expect(idle).toHaveBeenCalledTimes(2);
  unmount();
  expect(cancel).toHaveBeenCalledExactlyOnceWith(28);
});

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

it("skips layout reads for the first offscreen observation of an already pending part", () => {
  const { container } = render(<Markdown text={mixed} open keep="22:answer" />);
  const part = container.querySelector<HTMLElement>("[data-pending-part]")!;
  const zoom = vi.fn(() => 1.25);
  Object.defineProperty(part, "currentCSSZoom", { get: zoom });
  const initial = part.style.height;
  show(part, false);
  expect(zoom).not.toHaveBeenCalled();
  expect(part.style.height).toBe(initial);
  show(part, true);
  show(part, false, 2500);
  expect(part.style.height).toBe("2000px");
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

it("keeps headings, paths and links in order without mounting distant tables or code controls", async () => {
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
  await act(async () => path.blur());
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

it("reuses the pending words and headings of unchanged groups with a fresh keyboard target", () => {
  const text = mixed.replace("## 제목 0", "# <em>제목</em> 0").replace("## 제목 1", "### **제목** 1");
  const answer = (text: string) => render(<Markdown text={text} open keep="23:answer" />);
  const first = answer(text);
  const offsets = first.container.querySelector("[data-chunk-starts]")!.getAttribute("data-chunk-starts");
  const oldHeading = first.container.querySelector("h3")!;
  first.unmount();
  const words = vi.spyOn(plain, "preview");
  const headings = vi.spyOn(blocks, "headingTag");
  const { container } = answer(text + "\n\n끝");
  expect(words.mock.calls.length).toBeLessThanOrEqual(50);
  expect(headings.mock.calls.length).toBeLessThanOrEqual(50);
  const part = container.querySelector("[data-part]")!;
  expect(part.querySelector("h3")).not.toBe(oldHeading);
  expect(part.querySelector("h3")?.textContent).toBe("<em>제목</em> 0");
  expect(part.querySelector("em")).toBeNull();
  expect(part.querySelector("h5")?.textContent).toBe("제목 1");
  expect(part.querySelector("[data-chunk-starts]")!.getAttribute("data-chunk-starts")).toBe(offsets);
  expect(container.textContent).toContain("x = 114;");
  expect(container.textContent).toContain("끝");
  act(() => part.querySelector("button")!.focus());
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe("x = 0;");
});

it("rejects a preview with a changed middle chunk even if the outer headings are unchanged", () => {
  const { chunks } = read("# 첫째\n\n~~~\n이전 내용\n~~~\n\n## 둘째", false);
  const [link] = read("[현재 링크](https://example.com)", false).chunks;
  const draw = vi.fn(() => (
    <a key="link" href="https://example.com">
      현재 링크
    </a>
  ));
  const view = render(<>{pendingChunks(chunks, 0, draw, vi.fn())}</>);
  expect(view.container.textContent).toContain("이전 내용");
  const changed = [chunks[0]!, link!, chunks[2]!];
  view.rerender(<>{pendingChunks(changed, 0, draw, vi.fn())}</>);
  expect(draw).toHaveBeenCalledWith(link, 1);
  expect(view.container.textContent).toBe("첫째현재 링크둘째");
  expect(view.container.querySelector("button")).toBeNull();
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
  selection.setBaseAndExtent(text, "1. ".length, text, "1. item 0".length);
  show(first, true);
  expect(selection.anchorNode).toBe(text);
  expect(selection.toString()).toBe("item 0");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first.querySelector("li")?.textContent).toContain("item 0 ");
});

it("preserves a pressed paragraph while crossing the threshold and a focused copy control off screen", async () => {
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
  await act(async () => copy.blur());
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

it("keeps only coarse previews on a long return and opens one normal part at a time", () => {
  vi.useFakeTimers();
  const task = new Map<string, unknown>();
  const unit = (n: number) => `## 제목 ${n}\n\n본문 ${n}\n\n| 항목 |\n|---|\n| 값 ${n} |\n\n~~~\nx = ${n};\n~~~\n\n`;
  const text = Array.from({ length: 1600 }, (_, n) => unit(n)).join("");
  const reading = read(text, true);
  rememberReading(task, "1:answer", reading);
  const ui = (words: string) => (
    <OpenedContext.Provider value={task}>
      <Markdown text={words} open keep="1:answer" />
    </OpenedContext.Provider>
  );
  const { container, rerender } = render(ui(text));
  expect(reading.chunks.length).toBeGreaterThan(4096);
  expect(watched.size).toBeLessThan(reading.chunks.length / 150);
  expect(container.textContent).toContain("본문 954");
  const parts = () => container.querySelectorAll("[data-part]");
  expect([...parts()].at(-1)!.childElementCount).toBeLessThanOrEqual(12);
  expect([...parts()].at(-1)!.textContent).toContain("x = 1599;");
  const [first, second] = parts();
  const selected = getSelection()!;
  selected.selectAllChildren(first!);
  show(first!, true);
  expect(first!.isConnected).toBe(true);
  const before = selected.toString();
  rerender(ui(text + "도착한 글"));
  expect(selected.toString()).toBe(before);
  expect(container.textContent).toContain("도착한 글");
  act(() => {
    selected.removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
  });
  expect(first!.isConnected).toBe(false);
  show(parts()[0]!, true);
  expect(parts()[0]!.querySelectorAll("[data-chunk]").length).toBeLessThanOrEqual(50);
  expect(parts()[0]!.querySelector("pre")?.textContent).toBe("x = 0;");
  const expected = /x = \d+;/.exec(second!.textContent!)![0];
  act(() => second!.querySelector("button")!.focus());
  expect(document.activeElement?.textContent).toBe("복사");
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe(expected);
});

it("keeps the next link when focus moves inside a preview awaiting expansion", () => {
  const task = new Map<string, unknown>();
  const text = "[왼쪽](https://example.org/a) [오른쪽](https://example.org/b)\n\n" + mixed.repeat(6);
  rememberReading(task, "12:answer", read(text, true));
  const { container } = render(
    <OpenedContext.Provider value={task}>
      <Markdown text={text} open keep="12:answer" />
    </OpenedContext.Provider>,
  );
  const first = container.querySelector("[data-part]")!;
  expect(first).toHaveAttribute("data-preview-group");
  const [one, two] = first.querySelectorAll<HTMLElement>("[data-selectable]");
  act(() => one!.focus());
  show(first, true);
  act(() => two!.focus());
  expect(two).toHaveFocus();
  expect(first).toHaveAttribute("data-pending-part");
});

it("resumes keyboard navigation at the first and last copy controls of an offscreen code group", async () => {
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
  await act(async () => focus(container.querySelector("#after")));
  expect(part.querySelector("pre")).toBeNull();
  focus(part.querySelector("button"));
  expect(document.activeElement?.textContent).toBe("복사");
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")).toBe(
    [...part.querySelectorAll("pre")].at(-1),
  );
});

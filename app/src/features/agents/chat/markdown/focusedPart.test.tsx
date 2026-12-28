import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Markdown } from "./Markdown";
import s from "./Markdown.module.css";

const paragraph = "word ".repeat(5400);
const fences = Array.from({ length: 105 }, (_, i) => `~~~\ncode ${i}\n~~~\n\n`).join("");
const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "Markdown.module.css"), "utf8");

let notify: IntersectionObserverCallback;

beforeEach(() => {
  // The keyboard can reach a distant part before the viewport observer sees it.
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(callback: IntersectionObserverCallback) {
        notify = callback;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  getSelection()!.removeAllRanges();
  cleanup();
  vi.unstubAllGlobals();
});

function show(target: Element, isIntersecting: boolean) {
  const entry = { target, isIntersecting, boundingClientRect: { height: 1800 } } as IntersectionObserverEntry;
  notify([entry], {} as IntersectionObserver);
}

function distant(control: string) {
  // Vitest supplies module class names but does not load the style sheet into jsdom.
  const sheet = css.replace(/\.(part|chunk)\b/g, (_, key: "part" | "chunk") => `.${s[key]}`);
  const { container } = render(
    <>
      <style>{sheet}</style>
      <Markdown text={`${paragraph}\n\n${control}\n\n${fences}`} keep="1:answer" open onPath={() => {}} />
    </>,
  );
  const parts = container.querySelectorAll<HTMLElement>("[data-pending-part]");
  return { first: parts[0]!, next: parts[1]! };
}

it.each(["src/test.ts", "[docs](https://example.invalid)"])(
  "lets a focused %s outgrow the preview estimate",
  (text) => {
    const { first, next } = distant(text);
    const target = first.querySelector<HTMLElement>("[data-selectable]")!;
    act(() => target.focus());
    expect(target).toHaveFocus();
    expect(getComputedStyle(first).minHeight).toBe("max-content");
    expect(getComputedStyle(next).minHeight).not.toBe("max-content");
  },
);

it("lays out the wrapped paragraph before scrolling to the real code copy button", () => {
  const { first } = distant("");
  act(() => first.querySelector("button")!.focus());
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe("code 0");
  const before = first.querySelector<HTMLElement>("[data-chunk]")!;
  expect(getComputedStyle(before).contentVisibility).toBe("visible");
});

it.each([true, false])("keeps the words selected as soon as the viewport callback returns (near=%s)", (near) => {
  const { first } = distant("");
  if (!near) act(() => show(first, true));
  const selection = getSelection()!;
  let selected: Node | null = null;
  act(() => {
    show(first, near);
    // Native Find acts on the text that is displayed now, before React's next task.
    selected = document.createTreeWalker(first, NodeFilter.SHOW_TEXT).nextNode()!;
    selection.setBaseAndExtent(selected, 0, selected, 4);
    fireEvent(document, new Event("selectionchange"));
  });
  expect(selection.toString()).toBe("word");
  expect(selection.anchorNode === selected).toBe(true);
  expect(selection.focusNode === selected).toBe(true);
});

it.each([
  { start: 0, mark: ")" },
  { start: 998, mark: "." },
])("keeps the rendered numbering from $start with $mark while Find holds a list preview", ({ start, mark }) => {
  const list = Array.from({ length: 241 }, (_, i) => `${i ? 1 : start}${mark} **항목** ${i}\n`).join("");
  const { container } = render(<Markdown text={list + "\n" + fences} keep="1:answer" open />);
  const part = container.querySelector("[data-pending-part]")!;
  const run = part.querySelector<HTMLElement>("[data-plain-chunk]")!;
  const text = run.firstChild as Text;
  const lines = Array.from({ length: 120 }, (_, i) => `${start + i}. 항목 ${i}`);
  expect(run.childNodes).toHaveLength(1);
  expect(text.data).toBe(lines.join("\n"));
  expect(run.dataset.chunkStarts?.split(",").map(Number)).toEqual([0, 40, 80].map((i) => text.data.indexOf(lines[i]!)));
  const selection = getSelection()!;
  const at = text.data.indexOf("항목 40");
  selection.setBaseAndExtent(text, at, text, at + 5);
  act(() => show(part, true));
  expect(selection.anchorNode).toBe(text);
  expect(selection.toString()).toBe("항목 40");
  expect(run.textContent).toContain(lines[40]);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect([...part.querySelectorAll("ol")].map((list) => list.start)).toEqual([start, start + 40, start + 80]);
});

it("lets Find reach the last wrapped word even before the preview is observed", () => {
  const { first, next } = distant("");
  const text = first.querySelector("[data-plain-chunk]")!.firstChild as Text;
  const end = text.data.lastIndexOf("word") + 4;
  const selection = getSelection()!;
  selection.setBaseAndExtent(text, end - 4, text, end);
  fireEvent(document, new Event("selectionchange"));
  expect(getComputedStyle(first).minHeight).toBe("max-content");
  expect(getComputedStyle(next).minHeight).not.toBe("max-content");
  act(() => show(first, true));
  expect(selection.toString()).toBe("word");
  expect(selection.focusNode === text).toBe(true);
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(first).not.toHaveAttribute("data-pending-part");
  expect(getComputedStyle(first).minHeight).not.toBe("max-content");
});

it("uncovers just the pressed preview, then both ends of the drag until the selection moves", () => {
  const { first, next } = distant("");
  const words = first.querySelector("[data-plain-chunk]")!;
  fireEvent.pointerDown(words);
  expect(getComputedStyle(first).minHeight).toBe("max-content");
  expect(getComputedStyle(next).minHeight).not.toBe("max-content");
  act(() => show(first, true));
  const selection = getSelection()!;
  const end = next.querySelector("[data-plain-chunk]")!.firstChild!;
  selection.setBaseAndExtent(words.firstChild!, 0, end, 4);
  fireEvent(document, new Event("selectionchange"));
  fireEvent.pointerUp(document);
  expect(selection.anchorNode === words.firstChild).toBe(true);
  expect(getComputedStyle(first).minHeight).toBe("max-content");
  expect(getComputedStyle(next).minHeight).toBe("max-content");
  selection.setBaseAndExtent(end, 0, end, 4);
  fireEvent(document, new Event("selectionchange"));
  expect(first).not.toHaveAttribute("data-pending-part");
  expect(getComputedStyle(next).minHeight).toBe("max-content");
  selection.removeAllRanges();
  fireEvent(document, new Event("selectionchange"));
  expect(getComputedStyle(next).minHeight).not.toBe("max-content");
});

it("keeps a selected middle part readable only while it is near the viewport", () => {
  const { first, next } = distant("");
  const selection = getSelection()!;
  selection.selectAllChildren(first.parentElement!);
  fireEvent(document, new Event("selectionchange"));
  act(() => show(first, true));
  expect(first).toHaveAttribute("data-pending-part");
  expect(getComputedStyle(first).minHeight).toBe("max-content");
  expect(getComputedStyle(next).minHeight).not.toBe("max-content");
  act(() => show(first, false));
  expect(getComputedStyle(first).minHeight).not.toBe("max-content");
  act(() => show(next, true));
  expect(getComputedStyle(next).minHeight).toBe("max-content");
});

it("does not replace a preview when a link loses focus to a text selection", async () => {
  const { first } = distant("src/test.ts");
  const link = first.querySelector<HTMLElement>("[data-selectable]")!;
  act(() => link.focus());
  act(() => show(first, true));
  const words = document.createTreeWalker(first, NodeFilter.SHOW_TEXT).nextNode()!;
  expect(words.textContent?.startsWith("word")).toBe(true);
  const selection = getSelection()!;
  await act(async () => {
    link.blur();
    selection.setBaseAndExtent(words, 0, words, 4);
    document.dispatchEvent(new Event("selectionchange"));
  });
  expect(selection.toString()).toBe("word");
  expect(selection.anchorNode === words).toBe(true);
});

it("preserves the next Tab target between the browser's focusout and focusin tasks", async () => {
  const { first } = distant("[왼쪽](https://example.invalid/a) [오른쪽](https://example.invalid/b)");
  const [left, right] = first.querySelectorAll<HTMLElement>("[data-selectable]");
  act(() => left!.focus());
  act(() => show(first, true));
  expect(first).toHaveAttribute("data-pending-part");
  // Chromium can run microtasks when activeElement is still the body.
  await act(async () => {
    const active = vi.spyOn(document, "activeElement", "get").mockReturnValue(document.body);
    try {
      fireEvent.focusOut(left!, { relatedTarget: right });
      await Promise.resolve();
      expect(first).toHaveAttribute("data-pending-part");
    } finally {
      active.mockRestore();
    }
    right!.focus();
  });
  expect(right).toHaveFocus();
  expect(first).toHaveAttribute("data-pending-part");
});

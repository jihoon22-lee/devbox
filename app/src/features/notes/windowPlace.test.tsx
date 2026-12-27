import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { createSlot } from "./database/slot";
import { Preview } from "./Preview";
import { RenderedPreview } from "./RenderedPreview";
import type { ReadBlock } from "./readMarks";
import { drawLines, holdNote, NotesWire } from "./test-wire";
import { linesOf, readPlace, showPlace } from "./viewPlace";

// The preview imports libraries that probe canvas. Only DOM geometry is used here.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const paragraphs = Array.from({ length: 360 }, (_, i) => `문단 ${i} ${"글".repeat(260)}`).join("\n");

/** Give jsdom a scrolling page. The reader sets the height of the resting
 * sections. Each paragraph takes a known height once it is on screen. */
function layout(page: HTMLElement, height: number, paragraph: number) {
  const host = page.querySelector<HTMLElement>("[data-preview]")!;
  const fullTop = new WeakMap<Element, number>();
  const rows = () => [...page.querySelectorAll<HTMLElement>("[data-reading-section]")];
  const size = (row: HTMLElement) => Number.parseFloat(row.style.height) || row.childElementCount * paragraph;
  const sum = (parts: HTMLElement[]) => parts.reduce((n, row) => n + size(row), 0);
  const top = (row: HTMLElement) => sum(rows().slice(0, Number(row.dataset.readingSection)));
  let scroll = 0;
  const within = (y: number) => Math.max(0, Math.min(page.scrollHeight - height, y));
  Object.defineProperties(page, {
    clientHeight: { value: height },
    offsetHeight: { value: height },
    scrollHeight: { get: () => (host.hasAttribute("data-windowed") ? sum(rows()) : size(host)) },
    scrollTop: {
      get: () => within(scroll),
      set: (y: number) => {
        scroll = within(y);
      },
    },
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
    return size(this);
  });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const row = this.closest<HTMLElement>("[data-reading-section]");
    if (!row && this.parentElement === host) {
      if (!fullTop.has(this)) [...host.children].forEach((child, i) => fullTop.set(child, i * paragraph));
      return new DOMRect(0, fullTop.get(this)! - page.scrollTop, 400, paragraph);
    }
    if (!row) return new DOMRect(0, 0, 400, height);
    const y = top(row) - page.scrollTop;
    if (row === this) return new DOMRect(0, y, 400, size(row));
    return new DOMRect(0, y + [...row.children].indexOf(this) * paragraph, 400, paragraph);
  });
  const frames = () => {
    for (let i = 0; i < 6; i++) vi.advanceTimersToNextFrame();
  };
  const move = (y: number) => {
    page.scrollTop = y;
    fireEvent.scroll(page);
    frames();
  };
  frames();
  return { move, frames, rows, top };
}

test("a jump to the end stays at the end when the last section is taller than estimated", () => {
  const view = render(<RenderedPreview callouts result={drawLines({ text: paragraphs })} />);
  const page = view.getByRole("region");
  const { move, rows } = layout(page, 800, 60);
  expect(rows().at(-1)).toHaveAttribute("data-resting");
  move(page.scrollHeight);
  expect(rows().at(-1)).not.toHaveAttribute("data-resting");
  expect(page.scrollHeight - page.scrollTop).toBe(page.clientHeight);
});

test("End brings the last section into view even when the whole page is selected", () => {
  const view = render(<RenderedPreview callouts result={drawLines({ text: paragraphs })} />);
  const page = view.getByRole("region");
  const { move, rows } = layout(page, 800, 60);
  const selection = window.getSelection()!;
  selection.selectAllChildren(page);
  try {
    move(page.scrollHeight);
    expect(rows().at(-1)).not.toHaveAttribute("data-resting");
    expect(page.scrollHeight - page.scrollTop).toBe(page.clientHeight);
    expect(selection.isCollapsed).toBe(false);
  } finally {
    selection.removeAllRanges();
  }
});

test.each([0, 180])("the reader returns to a line inside the final raw HTML block after %i headings", (count) => {
  const prefix = `# 앞 ${"글".repeat(100)}\n\n`.repeat(count);
  const raw = Array.from({ length: 60 }, (_, i) => `<p>문단 ${i}</p>`).join("\n");
  const doc = linesOf(prefix + raw);
  const html = `${drawLines({ text: prefix }).html}<span data-at="${prefix.length}"></span>\n${raw}`;
  let blocks: ReadBlock[] = [];
  let prepare: ((at: number) => void) | undefined;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      onDrawn={(rows, show) => {
        blocks = rows;
        prepare = show;
      }}
    />,
  );
  const page = view.getByRole("region");
  const { move, frames } = layout(page, 800, 60);
  move(page.scrollHeight);
  expect(view.getByText("문단 46").getBoundingClientRect().top).toBe(-40);
  const saved = readPlace(page, blocks, doc);
  expect(saved).toEqual({ pos: prefix.length + raw.indexOf("<p>문단 46"), y: -40 });
  move(0);
  prepare?.(saved.pos);
  showPlace(page, blocks, doc, saved);
  frames();
  expect(view.getByText("문단 46").getBoundingClientRect().top).toBe(-40);
});

test.each([0, 80])("an image that loads late respects a move %i px from the end", (up) => {
  const result = drawLines({ text: paragraphs });
  result.html += '<span data-at="999999"></span>\n<p><img alt="그림" src="data:image/png;base64,AAAA"></p>';
  const view = render(<RenderedPreview callouts result={result} />);
  const page = view.getByRole("region");
  const { move, frames, rows } = layout(page, 800, 60);
  move(page.scrollHeight);
  const end = page.scrollTop;
  expect(end).toBeGreaterThan(0);
  const last = rows().at(-1)!;
  const image = last.querySelector("img")!;
  // The browser knows the new intrinsic height when it fires load. The
  // reader may have moved even if that scroll's event hasn't arrived yet.
  page.scrollTop -= up;
  last.style.height = `${last.offsetHeight + 600}px`;
  fireEvent.load(image);
  frames();
  expect(page.scrollTop).toBe(up ? end - up : end + 600);
});

test("shorter pictures fill the first viewport without waiting for a scroll", () => {
  const image = `<img src="data:image/png;base64,${"A".repeat(24 * 1024)}" alt="그림">`;
  const html = Array.from({ length: 20 }, (_, i) => `<span data-at="${i * 30}"></span>\n<p>${image}</p>\n`).join("");
  const view = render(<RenderedPreview callouts result={{ html, mermaid: [] }} />);
  const page = view.getByRole("region");
  const { rows } = layout(page, 294, 35);
  const resting = rows().find((row) => row.hasAttribute("data-resting"));
  expect(resting?.getBoundingClientRect().top).toBeGreaterThanOrEqual(page.clientHeight);
});

test("a split preview follows the same source paragraph across a redraw with new height estimates", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.render"] = drawLines;
  holdNote("a.md", paragraphs);
  const view = render(
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={() => {}} />
    </RpcProvider>,
  );
  const page = view.getByRole("region");
  await waitFor(() => expect(page.querySelector("[data-resting]")).not.toBeNull());
  const { move, rows, top, frames } = layout(page, 800, 60);
  for (let i = 1; i <= 5; i++) move(top(rows()[i]!) + 20);
  const place = () => [...page.querySelectorAll("p")].find((p) => p.textContent?.startsWith("문단 180 "));
  expect(place()?.getBoundingClientRect().top).toBe(-20);
  const old = rows()[0]!;
  act(() => holdNote("a.md", "추가\n" + paragraphs));
  await waitFor(() => expect(old.isConnected).toBe(false));
  frames();
  expect(place()?.getBoundingClientRect().top).toBe(-20);
  expect(page.querySelectorAll("p").length).toBeLessThan(200);
});

test.each(["details", "16 KiB"])(
  "a split preview keeps the same line across the %s boundary both ways",
  async (edge) => {
    const short = Array.from({ length: 240 }, (_, i) => `문단 ${i} ${"글".repeat(24)}`).join("\n");
    const windowed = short + "\n" + "끝".repeat(256);
    const full = edge === "details" ? windowed + "\n<details><summary>접기</summary>내용</details>" : short;
    const wire = new NotesWire();
    wire.handlers["notes.render"] = drawLines;
    holdNote("a.md", windowed);
    const view = render(
      <RpcProvider client={wire.client}>
        <Preview path="a.md" onOpenNote={() => {}} />
      </RpcProvider>,
    );
    const page = view.getByRole("region");
    await waitFor(() => expect(page.querySelector("[data-resting]")).not.toBeNull());
    const { move, rows, top, frames } = layout(page, 800, 60);
    const y = (n: number) =>
      [...page.querySelectorAll("p")].find((p) => p.textContent?.startsWith(`문단 ${n} `))?.getBoundingClientRect().top;
    // Jump past unmeasured sections. Their estimated heights differ from the full page.
    move(top(rows()[5]!) + 20);
    expect(y(180)).toBe(-20);
    act(() => holdNote("a.md", full));
    await waitFor(() => expect(rows()).toHaveLength(0));
    frames();
    expect.soft(y(180)).toBe(-20);
    move(150 * 60 + 15);
    expect(y(150)).toBe(-15);
    act(() => holdNote("a.md", windowed));
    await waitFor(() => expect(rows().length).toBeGreaterThan(0));
    frames();
    expect(y(150)).toBe(-15);
  },
);

test.each([1, 3, 181])("a split preview keeps its scroll past the last source mark (%i marks)", async (count) => {
  // The renderer marks an entire raw HTML block only once, before its first paragraph.
  const prefix = `# 앞 ${"글".repeat(100)}\n\n`.repeat(count - 1);
  const raw = Array.from({ length: 60 }, (_, i) => `<p>문단 ${i}</p>`).join("\n");
  const wire = new NotesWire();
  wire.handlers["notes.render"] = ({ text }) => ({
    html: `${drawLines({ text: prefix }).html}<span data-at="${prefix.length}"></span>\n${String(text).slice(prefix.length)}`,
    mermaid: [],
  });
  holdNote("a.md", prefix + raw);
  const view = render(
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={() => {}} />
    </RpcProvider>,
  );
  const page = view.getByRole("region");
  await waitFor(() => expect(page.querySelector("[data-preview] > *")).not.toBeNull());
  const { move, rows, frames } = layout(page, 800, 60);
  if (count === 181) {
    // The final section has one mark and is much taller than its estimate.
    expect(rows().at(-1)).toHaveAttribute("data-resting");
    move(page.scrollHeight);
  }
  move(page.scrollTop + view.getByText("문단 0").getBoundingClientRect().top + 1215);
  const before = view.getByText("문단 20");
  expect(before.getBoundingClientRect().top).toBe(-15);
  act(() => holdNote("a.md", prefix + raw.replace("문단 59", "수정한 끝")));
  await waitFor(() => expect(before.isConnected).toBe(false));
  frames();
  expect(view.getByText("문단 20").getBoundingClientRect().top).toBe(-15);
});

test("changing the editor beside a windowed preview leaves its sections and scroll untouched", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.render"] = drawLines;
  holdNote("a.md", paragraphs);
  const slot = createSlot();
  const split = (besideEditor: boolean, database?: typeof slot) => (
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={() => {}} besideEditor={besideEditor} database={database} />
    </RpcProvider>
  );
  const view = render(split(true));
  const page = view.getByRole("region");
  await waitFor(() => expect(page.querySelector("[data-resting]")).not.toBeNull());
  const { move, rows, top, frames } = layout(page, 800, 60);
  for (let i = 1; i <= 5; i++) move(top(rows()[i]!) + 20);
  const row = rows()[5]!;
  const block = row.querySelector("p")!;
  expect(block.getBoundingClientRect().top).toBe(-20);
  for (const next of [split(false), split(false, slot), split(true, slot)]) {
    view.rerender(next);
    frames();
    expect(block.isConnected).toBe(true);
    expect(block.getBoundingClientRect().top).toBe(-20);
  }
  expect(wire.requests("notes.render")).toHaveLength(1);
});

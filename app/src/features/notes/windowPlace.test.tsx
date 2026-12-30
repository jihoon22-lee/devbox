import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { createSlot } from "./database/slot";
import { Preview } from "./Preview";
import { RenderedPreview } from "./RenderedPreview";
import { liftMarks, type ReadBlock } from "./readMarks";
import { sanitizePreview } from "./safeHtml";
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
function layout(page: HTMLElement, height: number, paragraph: number, zoom = 1) {
  // Scrolling uses layout pixels while a client rect includes the UI scale.
  const rect = (top: number, size: number) => new DOMRect(0, top * zoom, 400 * zoom, size * zoom);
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
      return rect(fullTop.get(this)! - page.scrollTop, paragraph);
    }
    if (!row) return rect(0, height);
    const y = top(row) - page.scrollTop;
    if (row === this) return rect(y, size(row));
    return rect(y + [...row.children].indexOf(this) * paragraph, paragraph);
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

const tasks = drawLines({ text: Array.from({ length: 360 }, (_, i) => "- [ ] 할 일 " + i).join("\n") });

test("a tall section keeps the next controls at rest until they approach the screen", () => {
  const view = render(<RenderedPreview callouts result={tasks} onDrawn={(_, prepare) => prepare?.(7)} />);
  const page = view.getByRole("region");
  const second = page.querySelector<HTMLElement>('[data-reading-section="1"]')!;
  expect(second).toHaveAttribute("data-resting");
  const { move, top } = layout(page, 650, 70);
  expect(second.querySelector("input")).toBeNull();
  move(top(second) - 800);
  const input = second.querySelector("input");
  expect(input).not.toBeNull();
  expect(second.getBoundingClientRect().top).toBe(800);
  // Moving a little past the preload boundary does not redraw the controls.
  move(top(second) - 1400);
  expect(second.querySelector("input")).toBe(input);
  move(0);
  expect(second).toHaveAttribute("data-resting");
});

test("the first screen fills even when a tall section is much shorter than estimated", () => {
  const view = render(<RenderedPreview callouts result={tasks} />);
  const page = view.getByRole("region");
  const { rows } = layout(page, 650, 8);
  const resting = rows().find((row) => row.hasAttribute("data-resting"));
  expect(resting?.getBoundingClientRect().top).toBeGreaterThanOrEqual(page.clientHeight);
});

test("a jump to the end stays at the end when the last section is taller than estimated", () => {
  const view = render(<RenderedPreview callouts result={drawLines({ text: paragraphs })} />);
  const page = view.getByRole("region");
  const { move, rows } = layout(page, 800, 60);
  expect(rows().at(-1)).toHaveAttribute("data-resting");
  move(page.scrollHeight);
  expect(rows().at(-1)).not.toHaveAttribute("data-resting");
  expect(page.scrollHeight - page.scrollTop).toBe(page.clientHeight);
});

const linked = () => drawLines({ text: '<a href="a.md">링크</a>\n- [ ] 할 일\n' + paragraphs });

test.each(["reader", "link"])("plain Home and End jump once in a windowed %s without moving focus", (where) => {
  const view = render(<RenderedPreview callouts tabIndex={0} result={linked()} />);
  const page = view.getByRole("region");
  const { rows, frames } = layout(page, 646, 60);
  const target = where === "reader" ? page : view.getByRole("link");
  target.focus();
  const before = page.scrollHeight;
  const last = rows().at(-1)!;
  expect(last).toHaveAttribute("data-resting");

  // The browser must not keep animating over the reader's changing section heights.
  expect(fireEvent.keyDown(target, { key: "End" })).toBe(false);
  expect(page.scrollTop).toBe(page.scrollHeight - page.clientHeight);
  fireEvent.scroll(page);
  frames();
  expect(last).not.toHaveAttribute("data-resting");
  expect(page.scrollHeight).toBeGreaterThan(before);
  expect(page.scrollTop).toBe(page.scrollHeight - page.clientHeight);
  expect(target).toHaveFocus();

  expect(fireEvent.keyDown(target, { key: "Home" })).toBe(false);
  expect(page.scrollTop).toBe(0);
  fireEvent.scroll(page);
  frames();
  expect(page.scrollTop).toBe(0);
  expect(rows()[0]).not.toHaveAttribute("data-resting");
  expect(target).toHaveFocus();

  // A real move before the next frame wins. No pending key should pull it back to the edge.
  expect(fireEvent.keyDown(target, { key: "End" })).toBe(false);
  fireEvent.wheel(target, { deltaY: -80 });
  page.scrollTop -= 80;
  fireEvent.scroll(page);
  frames();
  expect(page.scrollHeight - page.clientHeight - page.scrollTop).toBe(80);
});

test("the windowed reader leaves selection, composition and other keyboard commands alone", () => {
  const view = render(<RenderedPreview callouts tabIndex={0} result={linked()} />);
  const page = view.getByRole("region");
  layout(page, 646, 60);
  const link = view.getByRole("link");
  link.focus();
  for (const option of [
    { ctrlKey: true },
    { metaKey: true },
    { altKey: true },
    { shiftKey: true },
    { isComposing: true },
    { keyCode: 229 },
    { cancelable: false },
  ]) {
    expect(fireEvent.keyDown(link, { key: "End", ...option })).toBe(true);
  }
  for (const key of ["Tab", " ", "PageDown", "ArrowDown"]) expect(fireEvent.keyDown(link, { key })).toBe(true);
  link.addEventListener("keydown", (event) => event.preventDefault(), { once: true });
  expect(fireEvent.keyDown(link, { key: "End" })).toBe(false);
  expect(page.scrollTop).toBe(0);

  const selection = window.getSelection()!;
  try {
    selection.selectAllChildren(link);
    expect(fireEvent.keyDown(link, { key: "End" })).toBe(true);
    expect(selection.toString()).toBe("링크");
    selection.collapse(link.firstChild!, 1);
    expect(fireEvent.keyDown(link, { key: "End" })).toBe(true);
    expect(selection.focusOffset).toBe(1);
    expect(page.scrollTop).toBe(0);
  } finally {
    selection.removeAllRanges();
  }
});

test("a nested control or scroller, a split preview and a replaced drawing keep native navigation", () => {
  const result = linked();
  const view = render(<RenderedPreview callouts tabIndex={0} result={result} onTask={() => true} />);
  const page = view.getByRole("region");
  layout(page, 646, 60);
  const link = view.getByRole("link");
  const own = (target: HTMLElement) => {
    target.focus();
    expect(target).toHaveFocus();
    expect(fireEvent.keyDown(target, { key: "End" })).toBe(true);
    expect(page.scrollTop).toBe(0);
  };
  own(view.getByRole("checkbox"));
  const parent = link.parentElement!;
  const input = parent.appendChild(document.createElement("input"));
  own(input);
  input.remove();
  for (const [name, value] of [
    ["contenteditable", "true"],
    ["role", "grid"],
    ["data-database-host", ""],
  ] as const) {
    parent.setAttribute(name, value);
    own(link);
    parent.removeAttribute(name);
  }
  parent.style.overflowX = "auto";
  own(link);
  parent.style.overflowX = "";

  view.rerender(<RenderedPreview callouts result={result} />);
  own(link);
  const short = drawLines({ text: "짧은 글\n".repeat(20) });
  view.rerender(<RenderedPreview callouts tabIndex={0} result={short} />);
  expect(page.querySelector("[data-windowed]")).toBeNull();
  expect(page.scrollHeight).toBeGreaterThan(page.clientHeight);
  own(page);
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

test.each(["paragraph", "table", "section", "nested paragraph"])(
  "a raw block starting with text keeps its place before a %s",
  (after) => {
    const nested = after === "nested paragraph";
    const rows = Array.from({ length: 30 }, (_, i) => `<tr><td>${i + 1}</td></tr>`).join("\n");
    const body = `첫 글${nested ? "<div>" : ""}<table>\n${rows}\n</table>`;
    const raw = `<section>${body}${nested ? "" : "</section>"}\n\n`;
    const following = after === "table" ? "<table><tr><td>뒤 표</td></tr></table>" : "뒤 문단";
    const source = raw + following + (nested ? "\n\n</div></section>" : "");
    const doc = linesOf(source);
    // The renderer strips the section tags, leaving the first letters and table under one mark.
    const first = `<span data-at="0"></span>\n${body}\n`;
    const next = `<span data-at="${raw.length}"></span>\n${after === "table" ? following : "<p>뒤 문단</p>"}`;
    const fragment = sanitizePreview(
      after === "section"
        ? `<div data-reading-section="0">${first}</div><div data-reading-section="1">${next}</div>`
        : first + next + (nested ? "</div>" : ""),
    );
    const blocks = liftMarks(fragment);
    const page = document.createElement("div");
    page.append(fragment);
    Object.defineProperty(page, "offsetHeight", { value: 200 });
    page.getBoundingClientRect = () => new DOMRect(0, 0, 400, 200);
    const place = (element: Element, top: number, height: number) => {
      element.getBoundingClientRect = () => new DOMRect(0, top - page.scrollTop, 400, height);
    };
    place(page.querySelector("span")!, 0, 20);
    place(page.querySelector("[data-wide]")!, 20, 620);
    place(blocks[1]!.element, nested ? 640 : 680, 40);

    // The 32 source lines occupy 640 pixels, excluding the gap before the next block.
    const expected = { pos: source.indexOf("<tr><td>20"), y: -5 };
    page.scrollTop = 405;
    expect.soft(readPlace(page, blocks, doc)).toEqual(expected);
    page.scrollTop = 0;
    showPlace(page, blocks, doc, expected);
    expect(page.scrollTop).toBe(405);
  },
);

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

test.each([
  { zoom: 1, height: 650, tail: 10, remaining: 50 },
  ...[0.9, 1, 1.25, 1.5].map((zoom) => ({ zoom, height: 768, tail: 16, remaining: 30 })),
])(
  "a short final estimate keeps the anchor at $zoom scale with $tail items",
  async ({ zoom, height, tail, remaining }) => {
    const root = document.documentElement;
    const previous = root.style.zoom;
    try {
      root.style.zoom = String(zoom);
      const text = Array.from({ length: 144 + tail }, (_, i) => `- [ ] 할 일 ${i} ${"글".repeat(80)}`).join("\n");
      const wire = new NotesWire();
      wire.handlers["notes.render"] = drawLines;
      holdNote("a.md", text);
      const view = render(
        <RpcProvider client={wire.client}>
          <Preview path="a.md" onOpenNote={() => {}} />
        </RpcProvider>,
      );
      const page = view.getByRole("region");
      await waitFor(() => expect(page.querySelector("[data-resting]")).not.toBeNull());
      const { move, rows, top, frames } = layout(page, Math.floor(height / zoom), 70, zoom);
      move(page.scrollHeight);
      move(top(rows()[4]!) - remaining);
      const item = () => [...page.querySelectorAll("ul")].find((ul) => ul.textContent?.trim().startsWith("할 일 143 "));
      expect(item()?.getBoundingClientRect().top).toBeCloseTo((remaining - 70) * zoom);
      const before = item()!;
      // Each item is estimated at 50 layout pixels, then expands to 70.
      act(() => holdNote("a.md", text + "!"));
      await waitFor(() => expect(before.isConnected).toBe(false));
      frames();
      expect(item()?.getBoundingClientRect().top).toBeCloseTo((remaining - 70) * zoom);
    } finally {
      root.style.zoom = previous;
    }
  },
);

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

import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { createSlot } from "./database/slot";
import { Preview } from "./Preview";
import { RenderedPreview } from "./RenderedPreview";
import { drawLines, holdNote, NotesWire } from "./test-wire";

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
  const rows = () => [...page.querySelectorAll<HTMLElement>("[data-reading-section]")];
  const size = (row: HTMLElement) => Number.parseFloat(row.style.height) || row.childElementCount * paragraph;
  const sum = (parts: HTMLElement[]) => parts.reduce((n, row) => n + size(row), 0);
  const top = (row: HTMLElement) => sum(rows().slice(0, Number(row.dataset.readingSection)));
  let scroll = 0;
  const within = (y: number) => Math.max(0, Math.min(page.scrollHeight - height, y));
  Object.defineProperties(page, {
    clientHeight: { value: height },
    offsetHeight: { value: height },
    scrollHeight: { get: () => sum(rows()) },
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

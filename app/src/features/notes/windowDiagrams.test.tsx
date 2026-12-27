import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RenderedPreview } from "./RenderedPreview";

const draw = vi.hoisted(() => vi.fn(async (_id: string, _source: string) => ({ svg: "<svg><text>그림</text></svg>" })));
vi.mock("mermaid", () => ({ default: { initialize() {}, render: draw } }));
const mermaid = ["graph TD; A-->B", "graph TD; C-->D", "graph TD; E-->F"];
const html = Array.from({ length: 360 }, (_, i) => {
  const index = [0, 36, 288].indexOf(i);
  const block =
    index === -1 ? "<p>" + "본문".repeat(160) + "</p>" : `<div class="mermaid-block" data-idx="${index}"></div>`;
  return `<span data-at="${i * 500}"></span>\n${block}\n`;
}).join("");

const later = (ms: number) => () =>
  new Promise<{ svg: string }>((resolve) => {
    setTimeout(() => resolve({ svg: "<svg><text>완료</text></svg>" }), ms);
  });
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  draw.mockClear();
});

test("a slow first section does not consume another section's diagram timeout", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  draw.mockImplementationOnce(later(9_000)).mockImplementationOnce(later(2_000));
  const view = render(<RenderedPreview result={{ html, mermaid }} callouts />);
  await vi.advanceTimersByTimeAsync(11_001);
  expect(draw.mock.calls.map(([, source]) => source)).toEqual(mermaid.slice(0, 2));
  expect(view.container.querySelector('[data-idx="1"] svg')).toHaveTextContent("완료");
});

test("leaving a queued section skips its renderer and returning draws only the current blocks", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  draw.mockImplementationOnce(later(300));
  let prepare: ((at: number) => void) | undefined;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid }}
      callouts
      onDrawn={(_, show) => {
        prepare = show;
      }}
    />,
  );
  await vi.advanceTimersByTimeAsync(1);
  expect(draw).toHaveBeenCalledOnce();
  act(() => prepare!(288 * 500));
  await vi.advanceTimersByTimeAsync(400);
  expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[0], mermaid[2]]);
  expect(view.container.querySelector('[data-idx="2"] svg')).toHaveTextContent("그림");
  act(() => prepare!(0));
  await vi.advanceTimersByTimeAsync(0);
  expect(view.container.querySelectorAll(".mermaid-block svg")).toHaveLength(2);
});

test("a blocked source remains inert and does not delay the next visible diagram", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const refused = "graph TD; A[<img src=x>]";
  const view = render(<RenderedPreview result={{ html, mermaid: [refused, ...mermaid.slice(1)] }} callouts />);
  await vi.advanceTimersByTimeAsync(1);
  expect(view.container.querySelector('[data-idx="0"] pre')?.textContent).toBe(refused);
  expect(view.container.querySelector("img")).toBeNull();
  expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[1]]);
});

import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RenderedPreview } from "./RenderedPreview";
import { readDiagrams } from "./readDiagrams";
import { trackReadingEnd } from "./readWindow";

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
  vi.unstubAllGlobals();
  vi.useRealTimers();
  draw.mockClear();
});

test("restoring a distant section never starts the drawings at the top of the note", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const view = render(
    <RenderedPreview result={{ html, mermaid }} callouts onDrawn={(_, prepare) => prepare?.(288 * 500)} />,
  );
  await vi.advanceTimersByTimeAsync(1);
  expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[2]]);
  expect(view.container.querySelector('[data-idx="2"] svg')).toHaveTextContent("그림");
});

test.each([
  [0, false],
  [80, false],
  [0, true],
  [80, true],
] as const)("a late drawing respects a move %i px from End, details %s", async (up, details) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  draw.mockImplementationOnce(later(300));
  const end = 360 * 500;
  const before = details
    ? "<details><summary>접기</summary>내용</details>" + html.replaceAll(/<div class="mermaid-block".*?<\/div>/g, "")
    : html;
  const final = before + `<span data-at="${end}"></span>\n<div class="mermaid-block" data-idx="0"></div>`;
  const view = render(
    <RenderedPreview result={{ html: final, mermaid }} callouts onDrawn={(_, prepare) => prepare?.(end)} />,
  );
  const page = view.getByRole("region");
  Object.defineProperties(page, {
    clientHeight: { value: 400 },
    scrollHeight: { get: () => (page.querySelector("svg") ? 2600 : 2000) },
  });
  page.scrollTop = 1600;
  await vi.advanceTimersByTimeAsync(1);
  expect(draw).toHaveBeenCalledOnce();
  page.scrollTop -= up;
  await vi.advanceTimersByTimeAsync(300);
  expect(page.querySelector("svg")).toHaveTextContent("완료");
  expect(page.scrollTop).toBe(up ? 1600 - up : 2200);
});

test.each([
  [0, false],
  [600, false],
  [0, true],
  [600, true],
] as const)(
  "an image loading in the same frame as a diagram respects a move %i px from End, details %s",
  async (up, details) => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "requestAnimationFrame", "cancelAnimationFrame"] });
    draw.mockImplementationOnce(later(300));
    const end = 360 * 500;
    const before =
      (details ? "<details><summary>접기</summary>내용</details>" : "") +
      html.replaceAll(/<div class="mermaid-block".*?<\/div>/g, "");
    const final =
      before +
      `<span data-at="${end}"></span>\n<div class="mermaid-block" data-idx="0"></div>
    <p><img alt="그림" src="data:image/png;base64,AAAA"></p>`;
    const view = render(
      <RenderedPreview result={{ html: final, mermaid }} callouts onDrawn={(_, prepare) => prepare?.(end)} />,
    );
    const page = view.getByRole("region");
    expect(!!page.querySelector("[data-windowed]")).toBe(!details);
    let imageHeight = 0;
    Object.defineProperties(page, {
      clientHeight: { value: 400 },
      scrollHeight: { get: () => (page.querySelector("svg") ? 2600 : 2000) + imageHeight },
      getBoundingClientRect: { value: () => new DOMRect(0, 0, 400, 400) },
    });
    page.scrollTop = 1600;
    fireEvent.scroll(page);
    await vi.advanceTimersByTimeAsync(301);
    expect(page.querySelector("svg")).toHaveTextContent("완료");
    expect(page.scrollTop).toBe(2200);
    // No scroll event or frame between the two loads. Moving back by the
    // diagram height lands exactly on the old end of the page.
    page.scrollTop -= up;
    imageHeight = 450;
    fireEvent.load(page.querySelector("img")!);
    vi.advanceTimersToNextFrame();
    expect(page.scrollTop).toBe(up ? 2200 - up : 2650);
  },
);

test("a full preview follows a late image only for the drawing scrolled to End", () => {
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  const preview = (label: string) => (
    <RenderedPreview
      callouts
      result={{ html: `<p><img alt="${label}" src="data:image/png;base64,AAAA"></p>`, mermaid: [] }}
    />
  );
  const view = render(preview("첫 그림"));
  const page = view.getByRole("region");
  let height = 2000;
  Object.defineProperties(page, {
    clientHeight: { value: 400 },
    scrollHeight: { get: () => height },
  });
  page.scrollTop = 1600;
  fireEvent.scroll(page);
  vi.advanceTimersToNextFrame();
  height += 600;
  fireEvent.load(view.getByAltText("첫 그림"));
  expect(page.scrollTop).toBe(2200);
  // A redraw reuses both the viewport and the host. Its old listener must be gone.
  height += 300;
  view.rerender(preview("다른 그림"));
  fireEvent.load(view.getByAltText("다른 그림"));
  expect(page.scrollTop).toBe(2200);
});

test("a diagram reaching the screen jumps ahead of queued background drawings", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let notify!: (entries: { target: Element; isIntersecting: boolean }[]) => void;
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(callback: typeof notify) {
        notify = callback;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  const node = document.createElement("section");
  document.createElement("div").append(node);
  const blocks = mermaid.map((_, i) => {
    const block = document.createElement("div");
    block.className = "mermaid-block";
    block.dataset.idx = String(i);
    node.append(block);
    return block;
  });
  draw.mockImplementationOnce(later(300));
  const end = trackReadingEnd(node);
  const drawings = readDiagrams(node, mermaid, true, end);
  try {
    drawings.watch(node);
    await vi.advanceTimersByTimeAsync(251);
    expect(draw).toHaveBeenCalledOnce();
    notify([{ target: blocks[2]!, isIntersecting: true }]);
    await vi.advanceTimersByTimeAsync(301);
    expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[0], mermaid[2], mermaid[1]]);
  } finally {
    drawings.stop();
  }
});

test("diagrams near the viewport take priority and a settled section finishes before it retires", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const observed = new Set<Element>();
  const disconnect = vi.fn(() => observed.clear());
  let notify!: (entries: { target: Element; isIntersecting: boolean }[]) => void;
  let root: Element | null | undefined;
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(callback: typeof notify, options?: IntersectionObserverInit) {
        notify = callback;
        root = options?.root as Element;
      }
      observe(node: Element) {
        observed.add(node);
      }
      unobserve(node: Element) {
        observed.delete(node);
      }
      disconnect = disconnect;
    },
  );
  let show!: (at: number) => void;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid }}
      callouts
      onDrawn={(_, prepare) => {
        show = prepare!;
      }}
    />,
  );
  await vi.advanceTimersByTimeAsync(1);
  expect(draw).not.toHaveBeenCalled();
  expect(root).toBe(view.getByRole("region"));
  const [first, second] = view.container.querySelectorAll(".mermaid-block");
  expect(observed).toEqual(new Set([first, second]));
  const near = (target: Element, isIntersecting = true) => ({ target, isIntersecting });
  draw.mockImplementationOnce(later(300));
  notify([near(first!), near(second!)]);
  await vi.advanceTimersByTimeAsync(1);
  notify([near(first!), near(second!, false)]);
  await vi.advanceTimersByTimeAsync(350);
  expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[0]]);
  expect(first!.querySelector("svg")).toHaveTextContent("완료");
  await vi.advanceTimersByTimeAsync(500);
  expect(second!.querySelector("svg")).toHaveTextContent("그림");
  act(() => show(288 * 500));
  const last = view.container.querySelector('[data-idx="2"]')!;
  expect(observed).toEqual(new Set([last]));
  notify([near(second!)]);
  await vi.advanceTimersByTimeAsync(1);
  expect(draw).toHaveBeenCalledTimes(2);
  view.unmount();
  expect(disconnect).toHaveBeenCalledOnce();
  notify([near(last)]);
  await vi.advanceTimersByTimeAsync(500);
  expect(draw).toHaveBeenCalledTimes(2);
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

test.each(["unwatch", "stop"])("retired diagrams skip Mermaid after waiting (%s)", async (retire) => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  vi.stubGlobal("IntersectionObserver", undefined);
  draw.mockImplementationOnce(later(300));
  const page = document.body.appendChild(document.createElement("main"));
  const count = document.body.childElementCount;
  const reader = (index: number) => {
    const viewport = page.appendChild(document.createElement("section"));
    const host = viewport.appendChild(document.createElement("div"));
    const block = host.appendChild(document.createElement("div"));
    block.className = "mermaid-block";
    block.dataset.idx = String(index);
    const drawings = readDiagrams(host, mermaid, true, trackReadingEnd(host));
    return { block, unwatch: drawings.watch(host)!, stop: drawings.stop };
  };
  // Each reader has started its own drain. Only the first can enter Mermaid.
  const first = reader(0);
  const retired = reader(1);
  const last = reader(2);
  try {
    await vi.advanceTimersByTimeAsync(1);
    const started = draw.mock.calls.map(([, source]) => source);
    const boards = document.body.childElementCount - count;
    if (retire === "unwatch") retired.unwatch();
    else retired.stop();
    await vi.advanceTimersByTimeAsync(300);
    expect(started).toEqual([mermaid[0]]);
    expect(boards).toBe(1);
    expect(document.body.childElementCount).toBe(count);
    expect(first.block.querySelector("svg")).toHaveTextContent("완료");
    expect(retired.block).toBeEmptyDOMElement();
    expect(last.block.querySelector("svg")).toHaveTextContent("그림");
    expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[0], mermaid[2]]);
  } finally {
    first.stop();
    retired.stop();
    last.stop();
    page.remove();
  }
});

test("retiring a running diagram preserves a new watch on the same block", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  draw.mockImplementationOnce(later(300));
  const host = document.createElement("section");
  document.createElement("div").append(host);
  const block = host.appendChild(document.createElement("div"));
  block.className = "mermaid-block";
  block.dataset.idx = "0";
  const drawings = readDiagrams(host, mermaid, false, trackReadingEnd(host));
  const count = document.body.childElementCount;
  try {
    const unwatch = drawings.watch(host)!;
    await vi.advanceTimersByTimeAsync(1);
    unwatch();
    block.dataset.idx = "2";
    drawings.watch(host);
    await vi.advanceTimersByTimeAsync(1);
    expect(draw).toHaveBeenCalledOnce();
    expect(document.body.childElementCount).toBe(count + 1);
    await vi.advanceTimersByTimeAsync(300);
    expect(draw.mock.calls.map(([, source]) => source)).toEqual([mermaid[0], mermaid[2]]);
    expect(block).toHaveTextContent("그림");
    expect(document.body.childElementCount).toBe(count);
  } finally {
    drawings.stop();
  }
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

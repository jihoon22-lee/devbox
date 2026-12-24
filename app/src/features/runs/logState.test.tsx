import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { streamFrame } from "../../rpc/frame";
import type { LogSource } from "../../rpc/gen/rpc";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunWire } from "./test-wire";

const GAP = "탭이 숨어 있던 동안의 줄은 빠졌습니다";
const ROW = 24;
const offsets = new WeakMap<Element, number>();
/** A list of ten rows that really scrolls: jsdom has no layout. */
const layout: [string, PropertyDescriptor][] = [
  ["offsetHeight", { get: () => 240 }],
  ["offsetWidth", { get: () => 800 }],
  ["clientHeight", { get: () => 240 }],
  [
    "scrollHeight",
    {
      get(this: HTMLElement) {
        return Number.parseFloat((this.firstElementChild as HTMLElement | null)?.style.height ?? "") || 0;
      },
    },
  ],
  [
    "scrollTop",
    {
      get(this: HTMLElement) {
        return offsets.get(this) ?? 0;
      },
      set(this: HTMLElement, value: number) {
        offsets.set(this, Math.max(0, Math.min(value, this.scrollHeight - this.clientHeight)));
      },
    },
  ],
  [
    "scrollTo",
    {
      value(this: HTMLElement, { top }: { top: number }) {
        this.scrollTop = top;
        // As in a browser, the event of a move comes later.
        setTimeout(() => this.dispatchEvent(new Event("scroll")));
      },
    },
  ],
];
beforeEach(() => {
  for (const [name, descriptor] of layout)
    Object.defineProperty(HTMLElement.prototype, name, { configurable: true, ...descriptor });
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p", unlinked: false });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  for (const [name] of layout) delete (HTMLElement.prototype as unknown as Record<string, unknown>)[name];
  resetWorkbench();
  useCurrentProject.setState({ id: undefined });
});

const pane = () => within(screen.getByRole("tabpanel"));
const log = () => pane().getByRole("log", { name: "로그 줄" });
/** The text of the row at the top of the list, and at its end. */
function lineAt(offset: number): string | undefined {
  const row = log().querySelector<HTMLElement>(`[style*="translateY(${offset}px)"]`);
  return row?.querySelector("time + span + span")?.textContent ?? row?.textContent ?? undefined;
}
const top = () => lineAt(Math.round(log().scrollTop / ROW) * ROW);
const bottom = () => lineAt(log().scrollHeight - ROW);
const count = () => pane().getByText(/· [\d,]+줄/).textContent;

const RUN: LogSource = { kind: "run", runId: "run-1" };
let time = 0;
/** Lets the list draw and its scroll events arrive. */
const settle = () => act(() => new Promise<void>((done) => setTimeout(done, 40)));
async function send(wire: RunWire, stream: number, texts: string[], source: LogSource = RUN) {
  const text = texts
    .map((text) => {
      // A container's lines have times of their own.
      time += 1;
      const ts = source.kind === "run" ? "2026-01-01T00:00:00Z" : `2026-01-01T00:00:00.${time}Z`;
      return `${JSON.stringify({ src: source, ts, stream: "stdout", text })}\n`;
    })
    .join("");
  const bytes = new TextEncoder().encode(text);
  for (let start = 0; start < bytes.length; start += 60_000)
    act(() => {
      for (const listen of wire.frames) listen(streamFrame(stream, 0, bytes.subarray(start, start + 60_000)));
    });
  if (!vi.isFakeTimers()) await settle();
}
const lines = (length: number, from = 1) => Array.from({ length }, (_, index) => `line ${from + index}`);
const lastStream = (wire: RunWire) => 100 + wire.requests("logs.open").length;
const closed = (wire: RunWire, stream: number) =>
  wire.sent.filter((message) => message.type === "streamClose" && message.stream === stream).length;
const away = () => act(() => void openTarget({ kind: "empty", id: "away" }));
async function back(kind: "run" | "container" = "run", id = "run-1") {
  act(() => void openTarget({ kind, id }));
  if (!vi.isFakeTimers()) await settle();
}
async function reply(wire: RunWire) {
  await act(async () => wire.reply("logs.open", { streamId: lastStream(wire) }));
}

async function open(wire: RunWire, kind: "run" | "container" = "run", id = "run-1") {
  renderSection(<></>, { client: wire.client });
  await screen.findByRole("complementary", { name: "목록" });
  await back(kind, id);
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => {});
}
/** Puts line `number` of a list that starts at line 1 at the top. */
function scrollTo(number: number) {
  log().scrollTop = (number - 1) * ROW;
  fireEvent.scroll(log());
}

test("coming back shows the same line at the top before and after the read, with the search words", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, lines(5000));
  await waitFor(() => expect(bottom()).toBe("line 5000"));
  scrollTo(1200);
  await userEvent.type(pane().getByRole("textbox", { name: "로그 검색" }), "ab+");
  await userEvent.click(pane().getByRole("checkbox", { name: "정규식" }));
  wire.holdLogs = true;
  away();
  expect(closed(wire, 101)).toBe(1);
  await back();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(top()).toBe("line 1200");
  expect(count()).toBe("따라가기 멈춤 · 500줄");
  await reply(wire);
  await send(wire, 102, lines(5000));
  await waitFor(() => expect(count()).toBe("따라가기 멈춤 · 5000줄"));
  expect(top()).toBe("line 1200");
  expect(pane().getByRole("textbox", { name: "로그 검색" })).toHaveValue("ab+");
  expect(pane().getByRole("checkbox", { name: "정규식" })).toBeChecked();
});

test("a followed log of 50,000 lines shows its last lines at once and changes once, also on a second visit", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, lines(50_000));
  await waitFor(() => expect(bottom()).toBe("line 50000"));
  wire.holdLogs = true;
  for (const visit of [2, 3]) {
    away();
    await back();
    await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(visit));
    // Before any answer.
    expect(bottom()).toBe("line 50000");
    expect(count()).toBe("따라가는 중 · 500줄");
    await reply(wire);
  }
  await send(wire, 103, lines(49_000));
  expect(count()).toBe("따라가는 중 · 500줄");
  await send(wire, 103, lines(1000, 49_001));
  await waitFor(() => expect(count()).toBe("따라가는 중 · 10000줄"));
  expect(bottom()).toBe("line 50000");
});

test("without the last line the new buffer comes after 5 seconds, or at the end of the stream", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, ["old"]);
  await waitFor(() => expect(bottom()).toBe("old"));
  wire.holdLogs = true;
  away();
  vi.useFakeTimers();
  await back();
  await act(async () => vi.advanceTimersByTimeAsync(4900));
  expect(bottom()).toBe("old");
  await act(async () => vi.advanceTimersByTimeAsync(200));
  expect(pane().queryByText("old")).toBeNull();
  expect(count()).toBe("따라가는 중 · 0줄");
  // An empty read does not replace what was kept before it.
  away();
  await back();
  expect(bottom()).toBe("old");
});

test("a read that fails shows its error and [다시 연결], which reads from nothing", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, ["old"]);
  await waitFor(() => expect(bottom()).toBe("old"));
  wire.holdLogs = true;
  away();
  await back();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  await act(async () => wire.fail("logs.open"));
  expect(pane().getByText("로그를 열지 못했습니다. 소스와 필터를 확인해 주세요.")).toBeVisible();
  expect(pane().queryByText("old")).toBeNull();
  await userEvent.click(pane().getByRole("button", { name: "다시 연결" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(pane().queryByText("old")).toBeNull();
});

test("[필터 적용] starts without the kept rows", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, ["old"]);
  await waitFor(() => expect(bottom()).toBe("old"));
  wire.holdLogs = true;
  away();
  await back();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  await userEvent.type(pane().getByRole("textbox", { name: "로그 검색" }), "x");
  await userEvent.click(pane().getByRole("button", { name: "필터 적용" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(pane().queryByText("old")).toBeNull();
  expect(count()).toBe("따라가는 중 · 0줄");
});

test("a disconnected daemon leaves the kept rows under its notice", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, ["old"]);
  await waitFor(() => expect(bottom()).toBe("old"));
  away();
  await act(async () => wire.close());
  await back();
  expect(pane().getByText("데몬 연결을 기다리는 중입니다.")).toBeVisible();
  expect(bottom()).toBe("old");
});

test("a container log keeps its lines, marks the gap once and goes on below it", async () => {
  const wire = new RunWire();
  const id = wire.containers[0]!.id;
  const source: LogSource = { kind: "container", id };
  await open(wire, "container", id);
  await send(wire, 101, ["kept"], source);
  await waitFor(() => expect(bottom()).toBe("kept"));
  wire.holdLogs = true;
  for (const visit of [2, 3]) {
    away();
    await back("container", id);
    await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(visit));
    expect(pane().getAllByText(GAP)).toHaveLength(1);
    expect(bottom()).toBe(GAP);
    expect(count()).toBe("따라가는 중 · 1줄");
    await reply(wire);
  }
  await send(wire, 103, ["new"], source);
  await waitFor(() => expect(bottom()).toBe("new"));
  expect([...log().querySelectorAll('[style*="translateY"]')].map((row) => row.textContent)).toEqual([
    expect.stringContaining("kept"),
    GAP,
    expect.stringContaining("new"),
  ]);
  expect(count()).toBe("따라가는 중 · 2줄");
});

test("a run log has no gap row, and what the reader added stays", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, ["old"]);
  await userEvent.click(pane().getByRole("button", { name: "소스 추가" }));
  await userEvent.selectOptions(pane().getByRole("combobox", { name: "소스 종류" }), "container");
  await userEvent.selectOptions(await pane().findByRole("combobox", { name: "컨테이너 선택" }), wire.containers[0]!.id);
  await userEvent.click(pane().getByRole("button", { name: "추가" }));
  expect(pane().getByText("컨테이너: owned-container")).toBeVisible();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  await send(wire, 102, ["mixed"]);
  await waitFor(() => expect(bottom()).toBe("mixed"));
  wire.holdLogs = true;
  away();
  await back();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(3));
  expect(pane().getByText("컨테이너: owned-container")).toBeVisible();
  expect(wire.request("logs.open", -1).params).toMatchObject({
    sources: [RUN, { kind: "container", id: wire.containers[0]!.id }],
    from: { offset: 0 },
  });
  expect(bottom()).toBe("mixed");
  expect(pane().queryByText(GAP)).toBeNull();
});

test("leaving a search of past lines comes back to the end with only the words kept", async () => {
  const wire = new RunWire();
  await open(wire);
  await send(wire, 101, lines(100));
  await waitFor(() => expect(bottom()).toBe("line 100"));
  await userEvent.type(pane().getByRole("textbox", { name: "로그 검색" }), "line");
  await userEvent.click(pane().getByRole("button", { name: "지난 로그 검색" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () =>
    wire.reply("logs.search", {
      items: [{ src: RUN, ts: "2025-01-01T00:00:00Z", stream: "stdout", text: "past" }],
      nextCursor: null,
    }),
  );
  expect(count()).toBe("검색 결과 · 1줄");
  wire.holdLogs = true;
  away();
  await back();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(2));
  expect(count()).toBe("따라가는 중 · 100줄");
  expect(bottom()).toBe("line 100");
  expect(pane().getByRole("textbox", { name: "로그 검색" })).toHaveValue("line");
});

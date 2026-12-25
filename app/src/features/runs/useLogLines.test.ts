import { act, renderHook } from "@testing-library/react";
import type { ClientState } from "../../rpc/client";
import type { ClientStream, StreamHandlers } from "../../rpc/client-streams";
import type { OpenLogs } from "../../rpc/gen/rpc";
import { type KeptLog, logKey, useKeptLog } from "./logState";
import { LiveLogBuffer } from "./model";
import { useLogLines } from "./useLogLines";

const session = vi.hoisted(() => ({
  client: {
    welcomeCount: 1,
    openStream: vi.fn<(method: string, params: OpenLogs, handlers: StreamHandlers) => Promise<ClientStream>>(),
  },
  state: "ready" as ClientState,
  generation: 1,
}));
vi.mock("../../rpc/RpcProvider", () => ({ useRpcSession: () => session }));

const source = { kind: "run", runId: "fixture" } as const;
const row = (text: string) => ({ src: source, ts: "2026-12-20T00:00:00Z", stream: "stdout", text });
const frame = (text: string) => new TextEncoder().encode(`${JSON.stringify(row(text))}\n`);
const handlers = (index = 0) => session.client.openStream.mock.calls[index]![2];

beforeEach(() => {
  vi.useFakeTimers();
  session.generation = 1;
  session.client.welcomeCount = 1;
  session.state = "ready";
  session.client.openStream.mockReset().mockImplementation(async (_, __, { onEnd }) => ({
    streamId: 1,
    end: vi.fn(onEnd),
    write: vi.fn(),
  }));
});
afterEach(() => {
  vi.useRealTimers();
});

test("publishes the first row immediately, then batches without delaying credit or mutating published rows", () => {
  const published = vi.spyOn(LiveLogBuffer.prototype, "snapshot");
  const { result } = renderHook(() => useLogLines([source], {}, 0));
  const { onData } = handlers();
  const ack = vi.fn();
  const bytes = frame("한글 🐈");
  const split = bytes.indexOf(0xf0) + 1;
  const initial = result.current;
  act(() => onData(bytes.subarray(0, split), ack));
  expect(result.current).toBe(initial);
  act(() => onData(bytes.subarray(split), ack));
  const first = result.current.lines;
  expect(first).toEqual([row("한글 🐈")]);
  for (let i = 0; i < 100; i++) act(() => onData(bytes, ack));
  expect(ack).toHaveBeenCalledTimes(102);
  expect(result.current.lines).toBe(first);
  expect(published).toHaveBeenCalledTimes(1);
  act(() => vi.advanceTimersByTime(20));
  expect(published).toHaveBeenCalledTimes(2);
  expect(first).toHaveLength(1);
  expect(result.current.lines).toEqual(Array(101).fill(row("한글 🐈")));
});

test.each([
  ["FIN", [], null],
  ["truncation", [123], "로그 줄을 끝까지 받지 못했습니다."],
  ["bad JSON", [123, 10], "로그를 읽지 못했습니다. 다시 연결해 주세요."],
  ["bad UTF-8", [255], "로그를 읽지 못했습니다. 다시 연결해 주세요."],
] as const)("flushes valid rows through %s and ignores late callbacks", (end, suffix, error) => {
  const { result } = renderHook(() => useLogLines([source], {}, 0));
  const { onData, onEnd } = handlers();
  const ack = vi.fn();
  act(() => {
    onData(frame("first"), ack);
    onData(frame("buffered"), ack);
    onData(Uint8Array.from([...frame("last"), ...suffix]), ack);
    if (end === "FIN" || end === "truncation") onEnd();
  });
  expect(result.current).toMatchObject({ lines: ["first", "buffered", "last"].map(row), error, ended: true });
  const finished = result.current;
  act(() => {
    onData(frame("late"), ack);
    onEnd();
    vi.advanceTimersByTime(100);
  });
  expect(result.current).toBe(finished);
  expect(ack).toHaveBeenCalledTimes(4);
});

test("keeps publishing during sustained traffic even without animation frames", () => {
  const { result } = renderHook(() => useLogLines([source], {}, 0));
  const { onData } = handlers();
  const ack = vi.fn();
  vi.spyOn(window, "requestAnimationFrame").mockReturnValue(1);
  act(() => onData(frame("first"), ack));
  for (let i = 0; i < 40; i++) {
    act(() => {
      onData(frame(String(i)), ack);
      vi.advanceTimersByTime(1);
    });
  }
  expect(result.current.lines.length).toBeGreaterThan(20);
  act(() => vi.advanceTimersByTime(20));
  expect(result.current.lines.at(-1)).toEqual(row("39"));
  expect(ack).toHaveBeenCalledTimes(41);
});

test.each(["batched", "separate"])("ignores stale stream callbacks after a %s reconnection", async (timing) => {
  let rejectOpen!: (error: Error) => void;
  session.client.openStream.mockImplementationOnce(
    () =>
      new Promise<ClientStream>((_, reject) => {
        rejectOpen = reject;
      }),
  );
  const { result, rerender } = renderHook(() => useLogLines([source], {}, 0));
  const stale = handlers();
  if (timing === "separate") {
    session.state = "reconnecting";
    rerender();
    expect(result.current.connected).toBe(false);
    expect(session.client.openStream).toHaveBeenCalledTimes(1);
  }
  session.client.welcomeCount++;
  session.state = "ready";
  rerender();
  expect(session.client.openStream).toHaveBeenCalledTimes(2);
  act(() => handlers(1).onData(frame("new"), vi.fn()));
  const ack = vi.fn();
  await act(async () => {
    stale.onData(frame("old"), ack);
    stale.onEnd();
    rejectOpen(new Error("late failure"));
  });
  expect(ack).toHaveBeenCalledTimes(1);
  expect(session.client.openStream).toHaveBeenCalledTimes(2);
  expect(result.current).toEqual({ lines: [row("new")], connected: true, ended: false, error: null });
});

test("cancels pending publication and closes each stream on replacement and unmount", async () => {
  const initialProps = { runId: "fixture", text: "", retry: 0 };
  const { result, rerender, unmount } = renderHook(
    ({ runId, text, retry }) => useLogLines([{ kind: "run", runId }], { text }, retry),
    { initialProps },
  );
  const ack = vi.fn();
  const replace = async (props: typeof initialProps, generation = 1) => {
    const index = session.client.openStream.mock.calls.length - 1;
    const active = handlers(index);
    const opened = await session.client.openStream.mock.results[index]!.value;
    act(() => {
      active.onData(frame("shown"), ack);
      active.onData(frame("pending"), ack);
    });
    expect(result.current.lines).toEqual([row("shown")]);
    session.generation = generation;
    rerender(props);
    expect(opened.end).toHaveBeenCalledTimes(1);
    const next = result.current;
    expect(next).toMatchObject({ lines: [], ended: false, error: null });
    act(() => {
      active.onData(frame("stale"), ack);
      active.onEnd();
      vi.advanceTimersByTime(20);
    });
    expect(result.current).toBe(next);
  };
  const changed = { ...initialProps, runId: "new" };
  await replace(changed);
  await replace({ ...changed, text: "different" });
  const retry = { ...changed, text: "different", retry: 1 };
  await replace(retry);
  await replace(retry, 2);
  const active = handlers(4);
  const opened = await session.client.openStream.mock.results[4]!.value;
  act(() => {
    active.onData(frame("first"), ack);
    active.onData(frame("pending"), ack);
  });
  unmount();
  active.onData(frame("disposed"), ack);
  expect(opened.end).toHaveBeenCalledTimes(1);
  expect(vi.getTimerCount()).toBe(0);
  expect(ack).toHaveBeenCalledTimes(15);
});

test("a container read that starts again does not show the kept lines twice", () => {
  const container = { kind: "container", id: "web" } as const;
  const at = (second: number, text: string) =>
    ({ src: container, ts: `2026-12-20T00:00:0${second}.000000000Z`, stream: "stdout", text }) as const;
  const kept = {
    current: { key: logKey([container], {}), rows: [at(1, "one"), at(2, "two")], top: 0 },
  };
  const { result } = renderHook(() => useLogLines([container], {}, 0, kept));
  const { onData } = handlers();
  // The read starts with the container's last lines: two that are kept, one more at the same moment, one later.
  const sent = [at(1, "one"), at(2, "two"), at(2, "two more"), at(3, "three")];
  act(() => onData(new TextEncoder().encode(sent.map((line) => `${JSON.stringify(line)}\n`).join("")), vi.fn()));
  // Nothing is missing between them, so no gap is shown.
  expect(result.current.lines).toEqual([at(1, "one"), at(2, "two"), at(2, "two more"), at(3, "three")]);
});

test("a container read that does not reach a kept line shows that lines are missing", () => {
  const container = { kind: "container", id: "web" } as const;
  const at = (second: number, text: string) =>
    ({ src: container, ts: `2026-12-20T00:00:0${second}.000000000Z`, stream: "stdout", text }) as const;
  const kept = { current: { key: logKey([container], {}), rows: [at(1, "one")], top: 0 } };
  const { result } = renderHook(() => useLogLines([container], {}, 0, kept));
  act(() => handlers().onData(new TextEncoder().encode(`${JSON.stringify(at(3, "three"))}\n`), vi.fn()));
  expect(result.current.lines).toEqual([at(1, "one"), { gap: true }, at(3, "three")]);
});

test.each([false, true])(
  "container replay preserves unseen older stderr and duplicate counts, overlap %s",
  (overlap) => {
    const src = { kind: "container", id: "test" } as const;
    const old = { ...row("same"), src, stream: "stdout", ts: "T2" } as const;
    const earlier = { ...old, stream: "stderr", ts: "T1" } as const;
    const kept = { current: { key: logKey([src], {}), rows: [old, old], top: 0 } };
    const { result } = renderHook(() => useLogLines([src], {}, 0, kept));
    const send = (lines: unknown[]) =>
      act(() => {
        handlers().onData(new TextEncoder().encode(lines.map((l) => JSON.stringify(l) + "\n").join("")), vi.fn());
        vi.advanceTimersByTime(20);
      });
    const later = { ...old, ts: "T3" };
    send(overlap ? [earlier, old, old, old, later] : [earlier, later]);
    const expected = overlap ? [old, old, earlier, old, later] : [old, old, { gap: true }, earlier, later];
    expect(result.current.lines).toEqual(expected);
    send([old, earlier]);
    expect(result.current.lines).toEqual([...expected, old, earlier]);
  },
);

test("suspension keeps the displayed position until replay catches up", async () => {
  const { result, rerender } = renderHook((paused: boolean) => useLogLines([source], {}, 0, undefined, paused), {
    initialProps: false,
  });
  const opened = await session.client.openStream.mock.results[0]!.value;
  act(() => handlers().onData(frame("before"), vi.fn()));
  rerender(true);
  expect(opened.end).toHaveBeenCalledOnce();
  act(() => handlers().onData(frame("hidden"), vi.fn()));
  expect(result.current.lines).toEqual([row("before")]);
  rerender(false);
  act(() => handlers(1).onData(frame("older"), vi.fn()));
  expect(result.current.lines).toEqual([row("before")]);
  act(() => handlers(1).onData(frame("before"), vi.fn()));
  expect(result.current.lines).toEqual([row("older"), row("before")]);
  expect(session.client.openStream).toHaveBeenCalledTimes(2);
});

test("round2 repeated file resumes share one text budget, preserving the reader's row", () => {
  const src = { kind: "file", path: "/logs/owned" } as const;
  const key = logKey([src], {});
  const kept: { current: KeptLog | undefined } = { current: undefined };
  const { result, rerender } = renderHook(
    (paused: boolean) => {
      const live = useLogLines([src], {}, 0, kept, paused);
      const place = useKeptLog(
        kept,
        { key, rows: live.lines, held: !!live.held, follow: false, searching: false, replaces: false },
        () => {},
      );
      return { lines: live.lines, place };
    },
    { initialProps: false },
  );
  const send = (at: number, texts: string[]) =>
    act(() => {
      const data = texts.map((text) => JSON.stringify({ ...row(text), src }) + "\n").join("");
      handlers(at).onData(new TextEncoder().encode(data), vi.fn());
    });
  send(0, ["x".repeat(3 * 1024 * 1024), "second", "reading"]);
  result.current.place.onTopChange(2);
  for (let i = 1; i <= 4; i++) {
    rerender(true);
    rerender(false);
    send(i, [String(i).repeat(3 * 1024 * 1024)]);
    const rows = result.current.lines;
    expect(rows.reduce((sum, r) => sum + ("gap" in r ? 0 : r.text.length), 0)).toBeLessThanOrEqual(4 * 1024 * 1024);
    expect("gap" in rows.at(-1)!).toBe(false);
    if (i === 1) {
      expect(result.current.place.startAt?.index).toBe(1);
      expect(rows[1]).toMatchObject({ text: "reading" });
    }
  }
});

test("round2 the gap itself and new rows count against the row cap", () => {
  const src = { kind: "file", path: "/logs/owned" } as const;
  const { result, rerender } = renderHook((paused: boolean) => useLogLines([src], {}, 0, undefined, paused), {
    initialProps: false,
  });
  const bytes = (text: string) => JSON.stringify({ ...row(text), src }) + "\n";
  act(() =>
    handlers().onData(
      new TextEncoder().encode(Array.from({ length: 10000 }, (_, i) => bytes(String(i))).join("")),
      vi.fn(),
    ),
  );
  rerender(true);
  expect(result.current.lines).toHaveLength(10000);
  expect(result.current.lines[0]).toMatchObject({ text: "1" });
  rerender(false);
  act(() => handlers(1).onData(new TextEncoder().encode(bytes("new")), vi.fn()));
  expect(result.current.lines).toHaveLength(10000);
  expect(result.current.lines[0]).toMatchObject({ text: "2" });
});

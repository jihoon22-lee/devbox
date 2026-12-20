import { ByteEcho, floodVerdict, MarkerScanner, percentile } from "../acceptance/measurement";
import { ClientStreams, type StreamHandlers } from "./rpc/client-streams";

test("producer marker is found before trimming a large callback and across chunk boundaries", () => {
  const scanner = new MarkerScanner("DONE-owned");
  expect(scanner.receive(new TextEncoder().encode("DONE-owned" + "x".repeat(32000)))).toBe(true);
  const split = new MarkerScanner("DONE-owned");
  expect(split.receive(new TextEncoder().encode("x".repeat(32000) + "DONE-"))).toBe(false);
  expect(split.receive(new TextEncoder().encode("owned" + "x".repeat(32000)))).toBe(true);
});

test("echo timing waits for matching one-byte reception and includes frontend send", async () => {
  let clock = 10;
  const echo = new ByteEcho(() => clock);
  const written: number[][] = [];
  const sample = echo.send(
    {
      write(bytes) {
        written.push([...bytes]);
      },
    },
    113,
  );
  echo.receive(Uint8Array.of(122));
  clock = 17;
  echo.receive(Uint8Array.of(27, 91, 72, 113));
  expect(await sample).toBe(7);
  expect(written).toEqual([[113]]);
});

test("missing echo fails and synchronous reception does not lose the sample", async () => {
  vi.useFakeTimers();
  const echo = new ByteEcho(() => 0);
  const absent = echo.send({ write() {} }, 113);
  const rejection = expect(absent).rejects.toThrow("timed out");
  await vi.advanceTimersByTimeAsync(1000);
  await rejection;
  expect(
    await echo.send(
      {
        write(bytes) {
          echo.receive(bytes);
        },
      },
      122,
    ),
  ).toBe(0);
  vi.useRealTimers();
});

test("echo reports timer delay and only the current wait's nonmatching data before late input and end", async () => {
  vi.useFakeTimers();
  try {
    let clock = 35;
    const echo = new ByteEcho(() => clock);
    echo.receive(Uint8Array.of(120));
    const timed = echo.send({ write() {} }, 113);
    echo.receive(Uint8Array.of(120));
    clock += 1410;
    vi.advanceTimersByTime(1000);
    echo.receive(Uint8Array.of(113));
    echo.fail();
    await expect(timed).rejects.toMatchObject({ reason: "timer", elapsedMs: 1410, otherData: true });
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("echo preserves the first stream end or synchronous rejection and refuses input after end", async () => {
  for (const endFirst of [true, false]) {
    let clock = 500;
    const echo = new ByteEcho(() => clock);
    let writes = 0;
    const streams = new ClientStreams(() => {
      writes++;
      clock += 4;
      if (endFirst) streams.reset();
      return false;
    });
    const entry = streams.begin({ onData: (bytes) => echo.receive(bytes), onEnd: () => echo.fail() });
    const stream = streams.attach(entry, { streamId: 1 });
    const failed = echo.send(stream, 113);
    streams.reset();
    await expect(failed).rejects.toMatchObject({
      reason: endFirst ? "ended" : "writeRejected",
      elapsedMs: 4,
      otherData: false,
    });
    await expect(echo.send(stream, 122)).rejects.toMatchObject({
      reason: "endedBeforeWrite",
      elapsedMs: null,
      otherData: false,
    });
    expect(writes).toBe(1);
  }
});

test.each([
  { stop: "timer", writes: 1, tag: "sc10-v1/warmup/1/timer/1000/0/0" },
  { stop: "ended", writes: 10, tag: "sc10-v1/warmup/10/ended/0/1/0" },
  { stop: "between", writes: 10, tag: "sc10-v1/sample/1/endedBeforeWrite/-/0/0" },
  { stop: "rejected", writes: 11, tag: "sc10-v1/sample/1/writeRejected/0/0/0" },
  { stop: "late", writes: 210, tag: "sc10-v1/sample/200/timer/1000/1/1" },
  { stop: "complete", writes: 210, tag: null },
])("the installed echo loop reports only the failed input ($stop)", async ({ stop, writes, tag }) => {
  const probe = await import("../acceptance/terminal-probe");
  vi.useFakeTimers();
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label: "popout-owned" } } });
  const root = document.createElement("div");
  let marker = "";
  const sent: number[] = [];
  const closed: string[] = [];
  const end = vi.fn();
  const client = {
    state: "ready",
    async call(method: string, args: { command: string; id: string }) {
      if (method === "terminal.create") {
        marker = args.command.match(/READY[A-F0-9]{32}/)![0];
        return { id: "fixture" };
      }
      closed.push(args.id);
      if (stop === "late" && closed.length === 1) throw new Error("private close detail");
    },
    async openStream(_method: string, _args: unknown, handlers: StreamHandlers) {
      const receive = (bytes: Uint8Array) => handlers.onData(bytes, () => {});
      receive(new TextEncoder().encode(marker));
      return {
        end,
        write(bytes: Uint8Array) {
          sent.push(...bytes);
          if (sent.length === writes) {
            if (stop === "timer") return;
            if (stop === "rejected") throw new Error("private write detail");
            if (stop === "ended" || stop === "late") {
              receive(Uint8Array.of(120));
              if (stop === "ended") handlers.onEnd();
              else setTimeout(() => receive(bytes), 1001);
              return;
            }
          }
          setTimeout(() => {
            receive(bytes);
            if (stop === "between" && sent.length === writes) handlers.onEnd();
          }, 3);
        },
      };
    },
  };
  Object.assign(root, { __reactFiber$owned: { memoizedProps: { client } } });
  document.body.append(root);
  try {
    const result = probe.echo(200).catch(probe.echoFailure);
    await vi.runAllTimersAsync();
    if (tag) {
      expect(await result).toBe(tag);
      expect(() => probe.echoFailure(new Error(tag))).toThrow("No echo sample");
    } else {
      expect(await result).toMatchObject({ warmup: 10, samples: Array(200).fill(3), pass: true });
    }
    expect(sent).toEqual(Array.from({ length: writes }, (_, i) => [113, 122, 119, 98][i % 4]));
    expect(closed).toEqual(["fixture"]);
    await probe.cleanup();
    expect(closed).toEqual(stop === "late" ? ["fixture", "fixture"] : ["fixture"]);
    expect(end).toHaveBeenCalledTimes(closed.length);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    root.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

test("percentiles use measured samples and flood verdict excludes pings outside output", () => {
  expect(percentile([4, 1, 3, 2], 0.5)).toBe(2);
  expect(percentile([4, 1, 3, 2], 0.95)).toBe(4);
  const during = Array.from({ length: 20 }, () => ({ started: 10, finished: 20, ms: 30 }));
  const outside = [
    { started: 0, finished: 20, ms: 900 },
    { started: 31, finished: 50, ms: 900 },
  ];
  expect(floodVerdict([...during, ...outside], 5, 30, 999)).toMatchObject({ p95: 30, pass: true });
  expect(floodVerdict(during, 5, 30, 1001).pass).toBe(false);
  expect(() => floodVerdict(outside, 5, 30, 1)).toThrow("Insufficient");
});

test("client discovery refuses browser/main and reads an existing native React provider", async () => {
  const { findClient } = await import("../acceptance/terminal-probe");
  expect(() => findClient()).toThrow("native popout");
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label: "main" } } });
  expect(() => findClient()).toThrow("native popout");
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label: "popout-owned" } } });
  const element = document.createElement("div");
  const client = { state: "ready", call() {}, openStream() {} };
  Object.assign(element, { __reactFiber$owned: { return: { memoizedProps: { value: { client } } } } });
  document.body.append(element);
  try {
    expect(findClient()).toBe(client);
  } finally {
    element.remove();
    vi.unstubAllGlobals();
  }
});

test("a browser, a production app or a popout never opens settings for the acceptance probe", async () => {
  const { performanceView } = await import("../acceptance/terminal-probe");
  const invoke = vi.fn(async () => "io.github.jihoon22lee.devbox");
  const settings = document.createElement("nav");
  settings.setAttribute("aria-label", "섹션");
  const button = document.createElement("button");
  button.setAttribute("aria-label", "설정");
  const clicked = vi.fn();
  button.onclick = clicked;
  settings.append(button);
  document.body.append(settings);
  try {
    await expect(performanceView()).rejects.toThrow();
    for (const label of ["main", "popout-owned"]) {
      vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label } }, invoke });
      await expect(performanceView()).rejects.toThrow();
    }
    expect(invoke).toHaveBeenCalledExactlyOnceWith("plugin:app|identifier");
    expect(clicked).not.toHaveBeenCalled();
  } finally {
    settings.remove();
    vi.unstubAllGlobals();
  }
});

test("a ping started during output remains in p95 even if it finishes after output", () => {
  const fast = Array.from({ length: 19 }, () => ({ started: 10, finished: 40, ms: 30 }));
  const slow = [
    { started: 10, finished: 160, ms: 150 },
    { started: 10, finished: 1010, ms: 1000 },
  ];
  expect(floodVerdict([...fast, ...slow], 5, 200, 10)).toMatchObject({ p95: 150, pass: false });
});

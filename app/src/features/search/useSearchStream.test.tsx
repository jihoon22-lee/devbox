import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { StreamHandlers } from "../../rpc/client-streams";
import type { SearchQuery } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NotesWire } from "../notes/test-wire";
import { recordSearch, searchTimings } from "./timings";
import { useSearchStream } from "./useSearchStream";

const query: SearchQuery = {
  text: "a",
  scopes: ["notes"],
  projectIds: null,
  regex: false,
  caseSensitive: false,
  limit: 20,
};
afterEach(cleanup);
const data = (text: string, rev = "1", done = true) =>
  new TextEncoder().encode(
    `${JSON.stringify({ scope: "notes", rev, done, truncated: false, items: [{ root: "vault", path: "a.md", title: text, line: null, snippet: text, rangesUtf16: [] }] })}\n`,
  );
function setup() {
  const wire = new NotesWire();
  const streams: { handlers: StreamHandlers; end: ReturnType<typeof vi.fn> }[] = [];
  vi.spyOn(wire.client, "openStream").mockImplementation(async (_method, _params, handlers) => {
    const end = vi.fn();
    streams.push({ handlers, end });
    return { streamId: streams.length, result: { streamId: streams.length }, end, write() {} };
  });
  const hook = renderHook(({ params }) => useSearchStream(params), {
    initialProps: { params: query },
    wrapper: ({ children }: { children: ReactNode }) => <RpcProvider client={wire.client}>{children}</RpcProvider>,
  });
  return { ...hook, wire, streams };
}
test("only a current completed stream counts once, even with a partial frame and duplicates", async () => {
  const { streams, wire, rerender, unmount } = setup();
  let now = 100;
  const clock = vi.spyOn(performance, "now").mockImplementation(() => now);
  try {
    await waitFor(() => expect(streams).toHaveLength(1));
    const params: SearchQuery = { ...query, text: "private query", scopes: ["notes", "files"], projectIds: ["p"] };
    rerender({ params });
    await waitFor(() => expect(streams).toHaveLength(2));
    const nextScope = new TextEncoder().encode(
      `${JSON.stringify({ scope: "files", rev: "1", done: true, truncated: false, items: [] })}\n`,
    );
    const ok = new Uint8Array([...data("private excerpt", "1", false), ...nextScope]);
    const ack = vi.fn();
    act(() => {
      streams[0]!.handlers.onData(ok, ack);
      streams[1]!.handlers.onData(ok.slice(0, 9), ack);
    });
    expect(searchTimings(wire.client)).toEqual([]);
    now += 33;
    act(() => {
      streams[1]!.handlers.onData(ok.slice(9), ack);
      streams[1]!.handlers.onData(ok, ack);
    });
    const rows = searchTimings(wire.client);
    expect(rows).toEqual([{ id: "p", lastMs: 33, succeeded: 1, samples: 1, p50Ms: 33, p95Ms: 33 }]);
    expect(ack).toHaveBeenCalledTimes(4);
    unmount();
    expect(searchTimings(wire.client)).toEqual(rows);
    expect(searchTimings(new NotesWire().client)).toEqual([]);
    expect(JSON.stringify(rows)).not.toMatch(/private|a\.md/);
  } finally {
    clock.mockRestore();
  }
});

test("a failed stream has no completion time, a successful retry does", async () => {
  const { result, streams, wire } = setup();
  await waitFor(() => expect(streams).toHaveLength(1));
  act(() => streams[0]!.handlers.onData(new TextEncoder().encode("invalid\n"), vi.fn()));
  act(() => streams[0]!.handlers.onData(data("late"), vi.fn()));
  expect(searchTimings(wire.client)).toEqual([]);
  act(() => result.current.retry());
  await waitFor(() => expect(streams).toHaveLength(2));
  act(() => streams[1]!.handlers.onData(data("ok"), vi.fn()));
  expect(searchTimings(wire.client)).toMatchObject([{ id: ":notes", samples: 1 }]);
});

test("a partial search reports its warning without crediting a successful timing sample", async () => {
  const { result, streams, wire } = setup();
  await waitFor(() => expect(streams).toHaveLength(1));
  const warning = {
    scope: "notes",
    rev: "1",
    done: false,
    truncated: false,
    items: [],
    warnings: ["indexUnavailable"],
  };
  act(() => streams[0]!.handlers.onData(new TextEncoder().encode(`${JSON.stringify(warning)}\n`), vi.fn()));
  act(() => streams[0]!.handlers.onData(data("partial"), vi.fn()));
  expect(searchTimings(wire.client)).toEqual([]);
  expect(result.current.groups.notes[0]?.snippet).toBe("partial");
  expect(result.current.error).toBeUndefined();
  act(() => result.current.retry());
  await waitFor(() => expect(streams).toHaveLength(2));
  act(() => streams[1]!.handlers.onData(data("complete"), vi.fn()));
  expect(searchTimings(wire.client)).toMatchObject([{ id: ":notes", samples: 1 }]);
});

test("multi-project and vault scopes never give a project credit for the whole run", () => {
  const client = new NotesWire().client;
  recordSearch(client, ["notes"], ["p"], 9);
  recordSearch(client, ["code"], ["p", "q"], 12);
  recordSearch(client, ["files"], null, 3);
  recordSearch(client, ["code"], ["../private.md"], 22);
  expect(searchTimings(client).map(({ id }) => id)).toEqual([":all", ":multiple", ":notes"]);
});

test("only recent numeric samples and a bounded set of project IDs remain until the daemon changes", () => {
  const wire = new NotesWire();
  const client = wire.client;
  for (let i = 0; i < 70; i++) recordSearch(client, ["files"], ["p" + i], i);
  for (let i = 0; i < 300; i++) recordSearch(client, ["code"], ["p7"], i);
  const rows = searchTimings(client);
  expect(rows).toHaveLength(64);
  expect(rows[0]).toMatchObject({ id: "p7", lastMs: 299, samples: 256, succeeded: 301, p50Ms: 171, p95Ms: 287 });
  expect(rows.some((row) => row.id === "p5")).toBe(false);
  expect(rows[1]?.id).toBe("p69");
  client.start();
  wire.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId: "first" });
  wire.close();
  wire.connect();
  wire.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId: "next" });
  expect(searchTimings(client)).toEqual([]);
  client.stop();
});

test("split UTF-8 JSON frames are decoded and every frame acknowledged", async () => {
  const { result, streams } = setup();
  await waitFor(() => expect(streams).toHaveLength(1));
  const bytes = data("한글");
  const marker = bytes.indexOf(0xed) + 1;
  const ack = vi.fn();
  act(() => streams[0]!.handlers.onData(bytes.subarray(0, marker), ack));
  expect(result.current.groups.notes).toEqual([]);
  act(() => streams[0]!.handlers.onData(bytes.subarray(marker), ack));
  expect(result.current.groups.notes[0]?.snippet).toBe("한글");
  expect(ack).toHaveBeenCalledTimes(2);
});
test("new query cancels the previous stream and ignores its late data", async () => {
  const { result, rerender, streams } = setup();
  await waitFor(() => expect(streams).toHaveLength(1));
  rerender({ params: { ...query, text: "b" } });
  await waitFor(() => expect(streams).toHaveLength(2));
  expect(streams[0]!.end).toHaveBeenCalled();
  act(() => streams[0]!.handlers.onData(data("stale"), () => {}));
  expect(result.current.groups.notes).toEqual([]);
  act(() => streams[1]!.handlers.onData(data("current"), () => {}));
  expect(result.current.groups.notes[0]?.snippet).toBe("current");
});
test("duplicate newer events during refresh open one stream and failures retain the last success", async () => {
  const { result, streams, wire } = setup();
  await waitFor(() => expect(streams).toHaveLength(1));
  act(() => streams[0]!.handlers.onData(data("keep", "2"), () => {}));
  act(() => {
    wire.emit("search.changed", { rev: "3" }, "3");
    wire.emit("search.changed", { rev: "3" }, "3");
  });
  await waitFor(() => expect(streams).toHaveLength(2));
  act(() => streams[1]!.handlers.onData(new TextEncoder().encode("bad json\n"), () => {}));
  expect(result.current.error).toBeDefined();
  expect(result.current.groups.notes[0]?.snippet).toBe("keep");
  act(() => streams[1]!.handlers.onData(data("bad late", "4"), () => {}));
  expect(result.current.groups.notes[0]?.snippet).toBe("keep");
});

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { StreamHandlers } from "../../../rpc/client-streams";
import type { DocKey, SearchChunk } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { followDocuments } from "../../../workbench/documents";
import { targetsIn } from "../../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { memoryJournal } from "../../documents/offlineJournal";
import { NotesSession } from "../../notes/session";
import { NotesWire } from "../../notes/test-wire";
import { useCurrentProject } from "../../projects/store";
import { SourceCommands } from "../SourceCommands";
import { useSource } from "../store";

// The source store restores the previous version's recent records at module load.
const { a, b, other } = vi.hoisted(() => {
  const a = { root: "project:p", path: "src/QuickOpen.ts" };
  const b = { root: a.root, path: "src/QueryObject.ts" };
  const other = { root: "project:q", path: a.path };
  const legacy = [other, b, a, { ...a, path: "../invalid" }].map((key) => ({
    ...key,
    title: null,
    line: null,
    snippet: key.path,
    rangesUtf16: [],
  }));
  localStorage.setItem("devbox.source.recent", JSON.stringify(legacy));
  return { a, b, other };
});

const opened = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root));
let unfollow = () => {};
afterEach(() => {
  vi.useRealTimers();
  unfollow();
  cleanup();
  localStorage.clear();
  resetWorkbench();
});

async function show(recent: DocKey[] = [], firstOpen?: Promise<void>) {
  const wire = new NotesWire();
  for (const file of [a, b, other]) wire.docs.write(file, "fixture");
  const streams: StreamHandlers[] = [];
  const ends: ReturnType<typeof vi.fn>[] = [];
  const open = vi.spyOn(wire.client, "openStream").mockImplementation(async (_method, _params, handlers) => {
    const streamId = streams.push(handlers);
    const end = vi.fn();
    ends.push(end);
    if (streamId === 1 && firstOpen) await firstOpen;
    return { streamId, result: { streamId }, write() {}, end };
  });
  useCurrentProject.setState({ id: "p" });
  useSource.setState({ recent, locations: {}, checks: {}, quickOpen: true });
  unfollow = followDocuments(wire.client);
  render(
    <RpcProvider client={wire.client}>
      <NotesSession journal={memoryJournal()} />
      <SourceCommands />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const input = () => screen.getByRole("textbox", { name: "파일 이름" });
  const change = (value: string) => fireEvent.change(input(), { target: { value } });
  const press = (key: string) => fireEvent.keyDown(input(), { key });
  const deliver = (
    index: number,
    keys: DocKey[],
    rev = "1",
    done = true,
    truncated = false,
    warnings?: SearchChunk["warnings"],
  ) => {
    const chunk: SearchChunk = {
      scope: "files",
      rev,
      done,
      truncated,
      warnings,
      items: keys.map((key) => ({ ...key, title: null, line: null, snippet: key.path, rangesUtf16: [[0, 1]] })),
    };
    act(() => streams[index]!.onData(new TextEncoder().encode(`${JSON.stringify(chunk)}\n`), () => {}));
  };
  const claimed = async (key: DocKey) => {
    await waitFor(() => expect(opened()).toStrictEqual([{ kind: "document", ...key }]));
    expect(screen.queryByRole("dialog")).toBeNull();
  };
  return { wire, open, streams, ends, input, change, press, deliver, claimed };
}

const advance = async (ms: number) => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
};

test("only the last edit starts a request at 20 ms and an edit ends an active stream immediately", async () => {
  const { streams, ends, open, change, deliver, press } = await show([a]);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  change("s");
  await advance(19);
  change("sr");
  await advance(19);
  expect(streams).toHaveLength(0);
  await advance(1);
  expect(streams).toHaveLength(1);
  expect(open.mock.calls[0]?.[1]).toMatchObject({ text: "sr" });
  deliver(0, [b], "1", false);
  change("src");
  expect(ends[0]).toHaveBeenCalledTimes(1);
  deliver(0, [a]);
  press("Enter");
  expect(opened()).toEqual([]);
  expect(screen.queryByRole("option")).toBeNull();
  await advance(20);
  expect(streams).toHaveLength(2);
});

test("the 20 ms debounce includes the time spent clearing the old list", async () => {
  const { streams, change } = await show([a]);
  const list = screen.getByRole("listbox");
  const remove = list.removeChild.bind(list);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  Object.defineProperty(list, "removeChild", {
    value(child: Node) {
      vi.advanceTimersByTime(8);
      return remove(child);
    },
  });
  change("ts");
  expect(list.children).toHaveLength(0);
  await advance(11);
  expect(streams).toHaveLength(0);
  await advance(1);
  expect(streams).toHaveLength(1);
});

test("composition and clearing the field each cancel a pending lookup", async () => {
  const { streams, input, change } = await show();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  change("s");
  await advance(19);
  fireEvent.compositionStart(input());
  await advance(20);
  expect(streams).toHaveLength(0);
  change("한");
  fireEvent.compositionEnd(input(), { data: "한" });
  await advance(19);
  change("");
  await advance(20);
  expect(streams).toHaveLength(0);
});

test("a full preview stops measuring rows but accepts arrows and later warnings until done", async () => {
  const { streams, open, change, deliver, press, claimed } = await show();
  const keys = [a, b, ...Array.from({ length: 298 }, (_, i) => ({ ...a, path: `src/file-${i}.ts` }))];
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  expect(open.mock.calls[0]?.[1]).toMatchObject({ limit: 300 });
  const list = screen.getByRole("listbox");
  deliver(0, keys.slice(0, 50), "1", false);
  expect(list.children).toHaveLength(50);
  deliver(0, keys.slice(50, 100), "1", false);
  expect(list.children).toHaveLength(100);
  const measure = vi.fn(() => 0);
  Object.defineProperty(list.children[0]!, "offsetTop", { get: measure });
  deliver(0, keys.slice(100, 150), "1", false, false, ["listingUnavailable"]);
  deliver(0, keys.slice(150, 200), "1", false);
  expect(measure).not.toHaveBeenCalled();
  press("ArrowDown");
  deliver(0, keys.slice(200, 250), "1", false);
  const selected = list.querySelector('[aria-selected="true"]');
  expect(selected).toHaveTextContent(b.path);
  expect(selected).toBeDisabled();
  press("Enter");
  expect(opened()).toEqual([]);
  deliver(0, keys.slice(250), "1");
  expect(selected).toBeEnabled();
  expect(screen.getByRole("alert")).toHaveTextContent(/파일 이름.*목록/);
  expect(screen.getByText(/검색어를 더 구체적으로 입력하세요/)).toBeVisible();
  press("Enter");
  await claimed(b);
});

test("a preview fills past invalid and duplicate hits and still rejects a 301st hit", async () => {
  const { streams, change, deliver, press } = await show();
  const keys = Array.from({ length: 300 }, (_, i) => ({ ...a, path: `src/file-${i}.ts` }));
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  const list = screen.getByRole("listbox");
  deliver(0, [a, a, other, { ...a, path: "../file.ts" }, ...keys.slice(4, 50)], "1", false);
  deliver(0, keys.slice(50, 100), "1", false);
  expect(list.children).toHaveLength(97);
  deliver(0, keys.slice(100, 150), "1", false);
  expect(list.children).toHaveLength(100);
  expect(list.lastElementChild).toHaveTextContent(keys[102]!.path);
  for (const start of [150, 200, 250]) deliver(0, keys.slice(start, start + 50), "1", false);
  deliver(0, [b]);
  expect(screen.getByRole("alert")).toBeVisible();
  expect(list.children).toHaveLength(0);
  press("Enter");
  expect(opened()).toEqual([]);
});

test("a late stream handle closes after a newer result, even when the user returns to the original text", async () => {
  let release!: () => void;
  const first = new Promise<void>((resolve) => {
    release = resolve;
  });
  const { streams, ends, change, deliver, press, claimed } = await show([], first);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  change("tsx");
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b]);
  await act(async () => {
    release();
  });
  expect(ends[0]).toHaveBeenCalledTimes(1);
  deliver(0, [a]);
  press("Enter");
  await claimed(b);
});

test("an IME session cancels the previous search and submits the committed text once", async () => {
  const { streams, ends, open, input, change, press, deliver } = await show([a]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [b], "1", false);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  fireEvent.compositionStart(input());
  expect(ends[0]).toHaveBeenCalledTimes(1);
  change("ㅎ");
  await advance(200);
  change("한");
  await advance(200);
  expect(streams).toHaveLength(1);
  press("Enter");
  expect(opened()).toEqual([]);
  fireEvent.compositionEnd(input(), { data: "한" });
  await advance(20);
  expect(streams).toHaveLength(2);
  expect(open.mock.calls[1]?.[1]).toMatchObject({ text: "한" });
});

test("a listing warning offers a retry instead of no matches and keeps truncated hits usable", async () => {
  const { streams, change, deliver, press, claimed, input } = await show([a]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [], "1", true, false, ["listingUnavailable"]);
  expect(screen.queryByText("일치하는 파일이 없습니다.")).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent(/파일 이름.*목록/);
  press("Enter");
  expect(opened()).toEqual([]);
  const retry = screen.getByRole("button", { name: "다시 시도" });
  retry.focus();
  fireEvent.click(retry);
  expect(input()).toHaveFocus();
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b], "2", true, true, ["listingUnavailable"]);
  expect(screen.getByRole("alert")).toHaveTextContent(/파일 이름.*목록/);
  expect(screen.getByText(/검색어를 더 구체적으로 입력하세요/)).toBeVisible();
  press("Enter");
  await claimed(b);
});

test.each([
  { count: 99, serverCut: false },
  { count: 100, serverCut: false },
  { count: 101, serverCut: false },
  { count: 101, serverCut: true },
])(
  "the local cap counts $count unique valid files once with server truncation $serverCut",
  async ({ count, serverCut }) => {
    const keys = Array.from({ length: count }, (_, i) => ({ ...a, path: `src/file-${i}.ts` }));
    const { streams, change, deliver } = await show(keys.slice(100));
    change("file");
    await waitFor(() => expect(streams).toHaveLength(1));
    deliver(0, keys.slice(0, 50), "1", false);
    deliver(0, keys.slice(50, 100), "1", false);
    // A duplicate, a hit in another project and an invalid path do not consume the limit.
    deliver(0, [keys[0]!, other, { ...a, path: "../file.ts" }, ...keys.slice(100)], "1", true, serverCut);
    const list = screen.getByRole("listbox");
    expect(list.children).toHaveLength(Math.min(count, 100));
    expect(list.lastElementChild).toHaveTextContent(keys[Math.min(count, 100) - 1]!.path);
    expect(screen.queryAllByText(/검색어를 더 구체적으로 입력하세요/)).toHaveLength(count > 100 ? 1 : 0);
  },
);

test("a disconnected file search offers a retry without showing a recent file", async () => {
  const { streams, change, deliver, input } = await show([a]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  act(() => streams[0]!.onEnd());
  expect(screen.queryByRole("option")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b]);
  expect(input()).toHaveFocus();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
});

test("losing the connection waits for a fresh search instead of reporting no matches", async () => {
  const { streams, change, deliver, wire, press, claimed } = await show([a]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  await act(async () => wire.close());
  expect(screen.queryByText("일치하는 파일이 없습니다.")).toBeNull();
  expect(screen.getByRole("status")).toHaveTextContent(/연결/);
  deliver(0, [a]);
  press("Enter");
  expect(opened()).toEqual([]);
  await act(async () => wire.connect());
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b]);
  press("Enter");
  await claimed(b);
});

test.each(["Enter", "click"])("%s opens a pane and a recent record of a DocKey only", async (action) => {
  const { streams, change, press, deliver, claimed } = await show();
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a]);
  if (action === "Enter") press("Enter");
  else fireEvent.click(screen.getByRole("option", { name: a.path }));
  await claimed(a);
  expect(JSON.parse(localStorage.getItem("devbox.source.recent")!)).toStrictEqual([a]);
});

test("legacy hits restore as keys and blank input shows only this project's recent files", async () => {
  const { streams, press, claimed } = await show(useSource.getInitialState().recent);
  expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual([b.path, a.path]);
  expect(streams).toHaveLength(0);
  press("Enter");
  await claimed(b);
  expect(JSON.parse(localStorage.getItem("devbox.source.recent")!)).toStrictEqual([b, other, a]);
});

test("Unicode whitespace including NEL keeps recent files available", async () => {
  const { streams, change, press, claimed } = await show([a]);
  change(" \u0085　");
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(a.path);
  press("Enter");
  await claimed(a);
  expect(streams).toHaveLength(0);
});

test("a BOM is literal search text and cannot silently select a recent file", async () => {
  const { wire, open, streams, change, press, deliver, claimed } = await show([a]);
  const file = { root: a.root, path: "src/\uFEFF.ts" };
  wire.docs.write(file, "fixture");
  change("\uFEFF");
  expect(screen.queryByRole("option")).toBeNull();
  await waitFor(() => expect(streams).toHaveLength(1));
  expect(open.mock.calls[0]?.[1]).toMatchObject({ text: "\uFEFF" });
  deliver(0, [file]);
  press("Enter");
  await claimed(file);
});

test("Enter confirming IME composition cannot open the previous selection", async () => {
  const { press, claimed } = await show([a]);
  const input = screen.getByRole("textbox", { name: "파일 이름" });
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(input).toBeVisible();
  press("Enter");
  await claimed(a);
});

test.each([null, { isComposing: true }, { keyCode: 229 }])(
  "IME Escape preserves Quick Open until a normal Escape (%j)",
  async (native) => {
    const { streams, input, change, press } = await show([a]);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    change("s");
    fireEvent.compositionStart(input());
    change("한");
    const end = () => fireEvent.compositionEnd(input(), { data: "한" });
    if (native) end();
    fireEvent.keyDown(input(), { key: "Escape", ...native });
    expect(input()).toHaveValue("한");
    expect(input()).toHaveFocus();
    expect(opened()).toEqual([]);
    if (!native) {
      await advance(20);
      expect(streams).toHaveLength(0);
      end();
    }
    press("Escape");
    expect(screen.queryByRole("dialog")).toBeNull();
    await advance(20);
    expect(streams).toHaveLength(0);
  },
);

test("arrow navigation scrolls just enough to reveal a clipped row while keeping input focus", async () => {
  const { press } = await show([a, b, { ...a, path: "src/third.ts" }]);
  const input = screen.getByRole("textbox", { name: "파일 이름" });
  const list = screen.getByRole("listbox");
  Object.defineProperty(list, "clientHeight", { value: 40 });
  Array.from(list.children).forEach((row, index) => {
    Object.defineProperties(row, { offsetTop: { value: index * 20 }, offsetHeight: { value: 20 } });
  });
  press("ArrowDown");
  expect(list.scrollTop).toBe(0);
  press("ArrowDown");
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent("src/third.ts");
  expect(list.scrollTop).toBe(20);
  press("ArrowUp");
  expect(list.scrollTop).toBe(20);
  press("ArrowUp");
  expect(list.scrollTop).toBe(0);
  list.scrollTop = 20;
  press("ArrowUp");
  expect(list.scrollTop).toBe(0);
  expect(input).toHaveFocus();
});

test("result changes reveal the same key after insertion, wrapping and deletion without scrolling its dialog", async () => {
  const { streams, wire, change, press, deliver, claimed } = await show();
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a, b]);
  press("ArrowDown");
  const list = screen.getByRole("listbox");
  const row = list.children[1]!;
  const dialog = screen.getByRole("dialog");
  dialog.scrollTop = 10;
  Object.defineProperty(list, "clientHeight", { value: 40 });
  Object.defineProperties(row, {
    offsetHeight: { value: 20 },
    offsetTop: {
      get: () => Array.from(list.children).indexOf(row) * 20 + (list.firstChild?.textContent === "wrapped.ts" ? 40 : 0),
    },
  });
  const refresh = async (keys: DocKey[], rev: string, scroll: number) => {
    const index = streams.length;
    act(() => wire.emit("search.changed", { rev }));
    await waitFor(() => expect(streams).toHaveLength(index + 1));
    deliver(index, keys, rev);
    expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
    expect(list.scrollTop).toBe(scroll);
    expect(dialog.scrollTop).toBe(10);
    expect(screen.getByRole("textbox", { name: "파일 이름" })).toHaveFocus();
  };
  await refresh([{ ...a, path: "short.ts" }, a, b], "2", 20);
  await refresh([{ ...a, path: "wrapped.ts" }, a, b], "3", 60);
  await refresh([b, a], "4", 0);
  press("Enter");
  await claimed(b);
});

test("clearing a scrolled search reveals the first recent file and ignores a late chunk", async () => {
  const { streams, change, press, deliver, claimed } = await show([b]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a], "1", false);
  const list = screen.getByRole("listbox");
  list.scrollTop = 80;
  change("");
  deliver(0, [a]);
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
  expect(list.scrollTop).toBe(0);
  press("Enter");
  await claimed(b);
});

test.each([false, true])(
  "a split response waits to pin its first result unless an arrow chose it (%s)",
  async (arrow) => {
    const { streams, change, press, deliver, claimed } = await show([b]);
    change("ts");
    await waitFor(() => expect(streams).toHaveLength(1));
    deliver(0, [a], "1", false);
    const partial = screen.getByRole("option", { name: a.path });
    expect(partial).toBeDisabled();
    fireEvent.click(partial);
    press("Enter");
    expect(opened()).toEqual([]);
    if (arrow) press("ArrowUp");
    deliver(0, [b]);
    expect(screen.getAllByRole("option").map((item) => item.textContent)).toEqual([b.path, a.path]);
    const target = arrow ? a : b;
    expect(screen.getByRole("option", { selected: true })).toHaveTextContent(target.path);
    press("Enter");
    await claimed(target);
  },
);

test("a failed partial result cannot pin the default selection on retry", async () => {
  const { streams, wire, change, press, deliver, claimed } = await show();
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a], "1", false);
  act(() => streams[0]!.onEnd());
  expect(screen.getByRole("alert")).toBeVisible();
  press("Enter");
  expect(opened()).toEqual([]);
  act(() => wire.emit("search.changed", { rev: "2" }));
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b, a], "2");
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
  press("Enter");
  await claimed(b);
});

test("truncated results with no project hits ask for a narrower search and never open stale recents", async () => {
  const { streams, wire, change, press, deliver } = await show([a]);
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [other], "1", false, true);
  expect(screen.getByRole("status")).toHaveTextContent("파일 찾는 중");
  deliver(0, []);
  expect(screen.queryByText("일치하는 파일이 없습니다.")).toBeNull();
  expect(screen.getByText(/검색어를 더 구체적으로 입력하세요/)).toBeVisible();
  press("Enter");
  expect(opened()).toEqual([]);
  act(() => wire.emit("search.changed", { rev: "2" }));
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [], "2");
  expect(screen.getByText("일치하는 파일이 없습니다.")).toBeVisible();
  change("");
  expect(screen.queryByText(/검색어를 더 구체적으로 입력하세요/)).toBeNull();
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(a.path);
});

test("typing hides prior matches immediately, ignoring Enter and late chunks until new matches arrive", async () => {
  const { streams, change, press, deliver, claimed } = await show([a]);
  change("src");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a], "1", false);
  change("src/");
  deliver(0, [b]);
  press("Enter");
  expect(screen.getByRole("dialog")).toBeVisible();
  expect(screen.queryByRole("option")).toBeNull();
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [b]);
  press("Enter");
  await claimed(b);
});

test("a project switch cancels the prior search, including a late result with the same path", async () => {
  const { streams, open, change, press, deliver, claimed } = await show();
  change("qo");
  await waitFor(() => expect(streams).toHaveLength(1));
  act(() => useCurrentProject.setState({ id: "q" }));
  change("qo");
  await waitFor(() => expect(streams).toHaveLength(2));
  expect(open.mock.calls[1]?.[1]).toMatchObject({ text: "qo", projectIds: ["q"] });
  deliver(0, [a]);
  press("Enter");
  expect(screen.queryByRole("option")).toBeNull();
  deliver(1, [a, other]);
  expect(screen.getAllByRole("option")).toHaveLength(1);
  press("Enter");
  await claimed(other);
});

test.each([false, true])(
  "refresh preserves a completed selection by key (arrow %s) and blocks old results",
  async (arrow) => {
    const { streams, wire, change, press, deliver, claimed } = await show();
    change("ts");
    await waitFor(() => expect(streams).toHaveLength(1));
    deliver(0, arrow ? [a, b] : [b, a]);
    if (arrow) press("ArrowDown");
    act(() => wire.emit("search.changed", { rev: "2" }));
    await waitFor(() => expect(streams).toHaveLength(2));
    expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
    expect(screen.getByRole("option", { selected: true })).toBeDisabled();
    press("Enter");
    expect(screen.getByRole("dialog")).toBeVisible();
    deliver(1, arrow ? [b, a] : [a, b], "2");
    expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
    press("Enter");
    await claimed(b);
  },
);

test("when a refresh removes the highlighted file, Enter cannot open a replacement by position", async () => {
  const { streams, wire, change, press, deliver, claimed } = await show();
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a, b]);
  press("ArrowDown");
  act(() => wire.emit("search.changed", { rev: "2" }));
  await waitFor(() => expect(streams).toHaveLength(2));
  deliver(1, [a], "2");
  press("Enter");
  expect(screen.getByRole("option", { name: a.path })).toHaveAttribute("aria-selected", "false");
  press("ArrowDown");
  press("Enter");
  await claimed(a);
});

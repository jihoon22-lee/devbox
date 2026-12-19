import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { StreamHandlers } from "../../../rpc/client-streams";
import type { DocKey, SearchChunk } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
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

afterEach(() => {
  cleanup();
  localStorage.clear();
});

async function show(recent: DocKey[] = []) {
  const wire = new NotesWire();
  for (const file of [a, b, other]) wire.docs.write(file, "fixture");
  const streams: StreamHandlers[] = [];
  const open = vi.spyOn(wire.client, "openStream").mockImplementation(async (_method, _params, handlers) => {
    streams.push(handlers);
    return { streamId: streams.length, result: { streamId: streams.length }, write() {}, end() {} };
  });
  useCurrentProject.setState({ id: "p" });
  useSource.setState({ layouts: new Map(), recent, locations: {}, quickOpen: true });
  render(
    <RpcProvider client={wire.client}>
      <NotesSession journal={memoryJournal()} />
      <SourceCommands navigate={() => {}} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const input = () => screen.getByRole("textbox", { name: "파일 이름" });
  const change = (value: string) => fireEvent.change(input(), { target: { value } });
  const press = (key: string) => fireEvent.keyDown(input(), { key });
  const deliver = (index: number, keys: DocKey[], rev = "1", done = true) => {
    const chunk: SearchChunk = {
      scope: "files",
      rev,
      done,
      truncated: false,
      items: keys.map((key) => ({ ...key, title: null, line: null, snippet: key.path, rangesUtf16: [[0, 1]] })),
    };
    act(() => streams[index]!.onData(new TextEncoder().encode(`${JSON.stringify(chunk)}\n`), () => {}));
  };
  const claimed = async (key: DocKey) => {
    await waitFor(() => expect(wire.requests("documents.claim")).toHaveLength(1));
    expect(wire.requests("documents.claim")[0]?.key).toStrictEqual(key);
    expect(screen.queryByRole("dialog")).toBeNull();
  };
  return { wire, open, streams, change, press, deliver, claimed };
}

test.each(["Enter", "click"])("%s sends only a DocKey in the first claim and recent storage", async (action) => {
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
  expect(input).toHaveFocus();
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

test("refresh keeps the highlighted file by key and cannot open the previous snapshot", async () => {
  const { streams, wire, change, press, deliver, claimed } = await show();
  change("ts");
  await waitFor(() => expect(streams).toHaveLength(1));
  deliver(0, [a, b]);
  press("ArrowDown");
  act(() => wire.emit("search.changed", { rev: "2" }));
  await waitFor(() => expect(streams).toHaveLength(2));
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
  expect(screen.getByRole("option", { selected: true })).toBeDisabled();
  press("Enter");
  expect(screen.getByRole("dialog")).toBeVisible();
  deliver(1, [b, a], "2");
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent(b.path);
  press("Enter");
  await claimed(b);
});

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

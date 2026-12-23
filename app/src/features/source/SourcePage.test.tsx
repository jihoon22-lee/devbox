import { isolateHistory } from "@codemirror/commands";
import { EditorSelection, EditorState, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { activeSource } from "../../shell/startSource";
import { DocumentCloseDialog } from "../documents/DocumentCloseDialog";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NotesSession } from "../notes/session";
import { NotesWire } from "../notes/test-wire";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { sourceSearch } from "./editor/location";
import { useSourceGit } from "./gitState";
import { SourceCommands } from "./SourceCommands";
import { SourceRoute } from "./SourcePage";
import { SourceSession } from "./session";
import { useSource } from "./store";

beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
  useSourceGit.setState({ entries: {}, confirmation: undefined });
});
const a = { root: "project:p", path: "a.ts" },
  b = { root: "project:p", path: "b.ts" };
function show(restore = false, initial = "/source", textA = "alpha") {
  const wire = new NotesWire();
  wire.handlers["git.log"] = () => [];
  wire.handlers["git.blame"] = () => [];
  wire.docs.write(a, textA);
  wire.docs.write(b, "beta");
  wire.handlers["files.stat"] = ({ key }) => {
    const file = key as typeof a;
    if (file.path === "gone.ts") throw new RpcError("files.not_found");
    return { key: file, kind: file.path === "link.ts" ? "symlink" : "file", readOnly: null, rev: { size: 5 } };
  };
  wire.docs.write({ root: "project:q", path: "q.ts" }, "other project");
  wire.handlers["projects.list"] = () => ({
    rev: "1",
    items: [
      { id: "p", name: "owned", path: "/owned/project", favorite: false, addedMs: 0 },
      { id: "q", name: "other", path: "/owned/q", favorite: false, addedMs: 0 },
    ],
  });
  wire.handlers["files.tree"] = (params) => ({
    entries: (params.projectId === "q" ? [{ root: "project:q", path: "q.ts" }] : [a, b]).map((key) => ({
      key,
      name: key.path,
      kind: "file",
    })),
    nextCursor: null,
  });
  useCurrentProject.setState({ id: "p" });
  useSource.setState({ layouts: new Map(), recent: [], locations: {}, quickOpen: false, reveal: undefined });
  const router = buildRouter(
    {
      frame: () => <Outlet />,
      pages: { "/source": { component: SourceRoute, validateSearch: sourceSearch } },
      settings: () => <p>설정</p>,
      popouts: [],
    },
    createMemoryHistory({ initialEntries: [initial] }),
  );
  const journal = memoryJournal();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <NotesSession journal={journal} />
        <SourceSession restore={restore} />
        <SourceCommands navigate={() => void router.navigate({ to: "/source" })} />
        <DocumentCloseDialog />
        <RouterProvider router={router} />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  return { wire, router, journal };
}
function type(input: HTMLElement, text: string) {
  const view = EditorView.findFromDOM(input)!;
  act(() =>
    view.dispatch({ changes: { from: view.state.doc.length, insert: text }, annotations: isolateHistory.of("full") }),
  );
}

test("restore the active split, checking files lazily without automatically starting language tools", async () => {
  const tabs = [
    { path: "a.ts", group: 0, pinned: true, active: true },
    { path: "unused.ts", group: 0, pinned: true, active: false },
    { path: "b.ts", group: 1, pinned: true, active: true },
  ];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 1 } }));
  const { wire } = show(true);
  await screen.findByRole("article", { name: "파일 a.ts" });
  await screen.findByRole("article", { name: "파일 b.ts" });
  await waitFor(() => expect(wire.requests("documents.claim")).toHaveLength(2));
  await act(() => useDocuments.getState().settled());
  expect(wire.requests("files.stat")).toHaveLength(2);
  expect(wire.requests("files.stat").map(({ key }) => key)).toEqual(expect.arrayContaining([a, b]));
  expect(wire.requests("lsp.open")).toHaveLength(0);
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("documents.save")).toHaveLength(0);
  expect(screen.getByRole("tab", { name: "unused.ts" })).toHaveAttribute("aria-selected", "false");
  const left = within(screen.getByRole("article", { name: "파일 a.ts" })).getByRole("textbox", { name: "코드 편집기" });
  fireEvent.focus(left);
  expect(JSON.parse(localStorage.getItem("devbox.workspace.v1.files.p")!).data.group).toBe(0);
  expect(wire.requests("lsp.open")).toHaveLength(0);
  fireEvent.pointerDown(left);
  await waitFor(() => expect(wire.requests("lsp.open")).toHaveLength(1));
});

test.each([
  ["gone.ts", false],
  ["link.ts", false],
  ["gone.ts", true],
  ["link.ts", true],
] as const)("never claims a missing or symbolic restored file (%s, linked %s)", async (path, linked) => {
  localStorage.setItem(
    "devbox.workspace.v1.files.p",
    JSON.stringify({ at: 10, data: { tabs: [{ path, group: 0, pinned: true, active: true }], group: 0 } }),
  );
  const { wire } = show(true, linked ? `/source?root=project%3Ap&path=${path}&line=2` : "/source");
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  expect(wire.requests("documents.claim")).toHaveLength(0);
  expect(wire.requests("files.create")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: path + " 닫기" }));
  await waitFor(() => expect(screen.queryByRole("tab", { name: path })).not.toBeInTheDocument());
  expect(localStorage.getItem("devbox.workspace.v1.files.p")).toBeNull();
});

test.each([false, true])("a restored or linked caret cannot split an emoji (linked %s)", async (linked) => {
  const tabs = [{ path: "a.ts", group: 0, pinned: true, active: true, view: { head: 1, top: 0, left: 0 } }];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 0 } }));
  show(true, linked ? "/source?root=project%3Ap&path=a.ts&line=1&column=2" : "/source", "😀b");
  const input = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("😀b"));
  const view = EditorView.findFromDOM(input)!;
  act(() => view.dispatch(view.state.replaceSelection("a")));
  expect(view.state.doc.toString()).toBe("a😀b");
});

test.each(["file", "symlink"])("explicitly opening a recreated %s rechecks a visible missing tab", async (kind) => {
  const key = { ...a, path: "gone.ts" };
  const tabs = [{ path: key.path, group: 0, pinned: true, active: true }];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 0 } }));
  const { wire } = show(true);
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  expect(wire.requests("documents.claim")).toHaveLength(0);
  wire.docs.write(key, "new file");
  wire.handlers["files.stat"] = () => ({ key, kind, readOnly: null, rev: { size: 8 } });
  await act(() => useSource.getState().open(key, { pinned: true }));
  await waitFor(() => expect(wire.requests("files.stat")).toHaveLength(2));
  if (kind === "file") {
    const input = await screen.findByRole("textbox", { name: "코드 편집기" });
    await waitFor(() => expect(input).toHaveTextContent("new file"));
    expect(wire.requests("documents.claim")).toHaveLength(1);
  } else {
    await screen.findByText("저장된 파일을 다시 열 수 없습니다");
    expect(wire.requests("documents.claim")).toHaveLength(0);
  }
  expect(wire.requests("lsp.open")).toHaveLength(0);
});

test("renaming into a missing restored split keeps exactly one editor, all edits and the original undo history", async () => {
  const gone = { ...a, path: "gone.ts" };
  const tabs = [
    { path: gone.path, group: 1, pinned: true, active: true },
    { path: a.path, group: 0, pinned: true, active: true },
  ];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 1 } }));
  const { wire } = show(true);
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  const source = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(source).toHaveTextContent("alpha"));
  type(source, " draft");
  const id = useDocuments.getState().find(a)!.id;
  act(() => useDocuments.getState().dispatch(id, { type: "moved", to: gone }));
  await screen.findAllByRole("tab", { name: "gone.ts" });
  const editors = screen.getAllByRole("textbox", { name: "코드 편집기" });
  type(editors[0]!, " one");
  type(editors.at(-1)!, " two");
  expect(useDocuments.getState().find(gone)).toMatchObject({ id, text: "alpha draft one two" });
  expect(editors).toEqual([source]);
  expect(screen.getAllByRole("tab", { name: "gone.ts" })).toHaveLength(1);
  fireEvent.keyDown(source, { key: "z", code: "KeyZ", ctrlKey: true });
  expect(useDocuments.getState().find(gone)?.text).toBe("alpha draft one");
  expect(wire.requests("documents.claim")).toHaveLength(1);
  expect(wire.requests("documents.save")).toHaveLength(0);
});

test("window close cancellation restores the cursor for the new document instance", async () => {
  show(true);
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  const input = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const old = useDocuments.getState().find(a)!.id;
  act(() => EditorView.findFromDOM(input)!.dispatch({ selection: { anchor: 4 } }));
  await act(async () => expect(await useDocuments.getState().prepareWindowClose()).toBe(true));
  await act(async () => {
    useDocuments.getState().cancelWindowClose();
    await useDocuments.getState().settled();
  });
  expect(useDocuments.getState().find(a)?.id).not.toBe(old);
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  expect(EditorView.findFromDOM(input)!.state.selection.main.head).toBe(4);
});

test("remounting the same open document preserves multiple selections", async () => {
  show(true);
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  const input = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const view = EditorView.findFromDOM(input)!;
  act(() => {
    view.dispatch({ effects: StateEffect.appendConfig.of(EditorState.allowMultipleSelections.of(true)) });
    view.dispatch({ selection: EditorSelection.create([EditorSelection.range(0, 1), EditorSelection.range(2, 4)]) });
  });
  fireEvent.click(screen.getByRole("button", { name: "다른 쪽으로 이동" }));
  const next = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(next).toHaveTextContent("alpha"));
  expect(EditorView.findFromDOM(next)!.state.selection.ranges.map((r) => [r.from, r.to])).toEqual([
    [0, 1],
    [2, 4],
  ]);
});

test("a burst of cursor and scroll events persists just the final position on page hide", async () => {
  show(true);
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  const input = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const view = EditorView.findFromDOM(input)!;
  const name = "devbox.workspace.v1.files.p";
  const writes = vi.spyOn(Storage.prototype, "setItem");
  const count = () => writes.mock.calls.filter(([key]) => key === name).length;
  act(() => {
    for (let i = 0; i < 80; i++) view.dispatch({ selection: { anchor: 0, head: i % 6 } });
    view.scrollDOM.scrollTop = 120;
    view.scrollDOM.scrollLeft = 17;
    fireEvent.scroll(view.scrollDOM);
  });
  expect(count()).toBe(0);
  fireEvent(window, new Event("pagehide"));
  expect(count()).toBe(1);
  const disk = localStorage.getItem(name)!;
  expect(JSON.parse(disk).data.tabs[0].view).toEqual({ head: 1, top: 120, left: 17 });
  expect(disk).not.toContain("alpha");
  fireEvent(window, new Event("pagehide"));
  expect(count()).toBe(1);
});

test("restored cursor is clamped to changed text, with independent horizontal and vertical scroll", async () => {
  const tabs = [{ path: "a.ts", group: 0, pinned: true, active: true, view: { head: 900, top: 105, left: 26 } }];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 0 } }));
  const { wire } = show(true);
  const input = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const view = EditorView.findFromDOM(input)!;
  expect(view.state.selection.main.head).toBe(5);
  expect([view.scrollDOM.scrollTop, view.scrollDOM.scrollLeft]).toEqual([105, 26]);
  expect(wire.requests("documents.save")).toHaveLength(0);
  expect(wire.requests("lsp.open")).toHaveLength(0);
});

test("a deep link overrides restoration exactly once, keeping later manual cursor movement", async () => {
  const tabs = [{ path: "a.ts", group: 0, pinned: true, active: true, view: { head: 4, top: 90, left: 27 } }];
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 0 } }));
  show(true, "/source?root=project%3Ap&path=a.ts&line=1&column=2");
  const read = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: "코드 편집기" }))!;
  await waitFor(() => expect(read().state.selection.main.head).toBe(1));
  act(() => read().dispatch({ selection: { anchor: 3 } }));
  fireEvent.click(screen.getByRole("button", { name: "b.ts" }));
  await waitFor(() => expect(read().state.doc.toString()).toBe("beta"));
  fireEvent.click(screen.getByRole("tab", { name: "a.ts" }));
  await waitFor(() => expect(read().state.doc.toString()).toBe("alpha"));
  expect(read().state.selection.main.head).toBe(3);
  expect([read().scrollDOM.scrollTop, read().scrollDOM.scrollLeft]).toEqual([0, 0]);
});

test("real source tabs keep independent undo through group moves and section navigation", async () => {
  const { router } = show();
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha"));
  type(screen.getByRole("textbox", { name: "코드 편집기" }), " one");
  fireEvent.click(screen.getByRole("button", { name: "b.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("beta"));
  type(screen.getByRole("textbox", { name: "코드 편집기" }), " two");
  fireEvent.click(screen.getByRole("tab", { name: "a.ts" }));
  const dragData: Record<string, string> = {};
  const dataTransfer = {
    setData: (type: string, value: string) => {
      dragData[type] = value;
    },
    getData: (type: string) => dragData[type] ?? "",
  };
  fireEvent.dragStart(screen.getByRole("tab", { name: "a.ts" }), { dataTransfer });
  fireEvent.drop(screen.getByRole("region", { name: "오른쪽으로 분할" }), { dataTransfer });
  const right = screen.getByRole("region", { name: "오른쪽 편집기" });
  expect(within(right).getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha one");
  await act(async () => {
    await router.navigate({ to: "/settings" });
  });
  await act(async () => {
    await router.navigate({ to: "/source" });
  });
  const back = within(screen.getByRole("region", { name: "오른쪽 편집기" })).getByRole("textbox", {
    name: "코드 편집기",
  });
  fireEvent.keyDown(back, { key: "z", code: "KeyZ", ctrlKey: true });
  expect(useDocuments.getState().find(a)?.text).toBe("alpha");
  expect(useDocuments.getState().find(b)?.text).toBe("beta two");
});
test("the tab close dialog keeps the buffer until the explicit durable draft choice", async () => {
  const { wire } = show();
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha"));
  type(screen.getByRole("textbox", { name: "코드 편집기" }), " draft");
  fireEvent.click(screen.getByRole("button", { name: "a.ts 닫기" }));
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  expect(useDocuments.getState().find(a)?.text).toBe("alpha draft");
  fireEvent.click(within(dialog).getByRole("button", { name: "초안 유지" }));
  await waitFor(() => expect(screen.queryByRole("tab", { name: "a.ts" })).toBeNull());
  expect(wire.docs.journals.get(JSON.stringify([a.root, a.path]))).toMatchObject({ text: "alpha draft" });
  expect(wire.docs.count("documents.save")).toBe(0);
});

test("source navigation exposes keyboard-selectable files changes and branches without losing dirty tabs", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha"));
  type(screen.getByRole("textbox", { name: "코드 편집기" }), " retained");
  const files = screen.getByRole("tab", { name: "파일" });
  expect(files).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(files, { key: "ArrowRight" });
  expect(screen.getByRole("tab", { name: "변경" })).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(screen.getByRole("tab", { name: "변경" }), { key: "End" });
  expect(screen.getByRole("tab", { name: "브랜치" })).toHaveAttribute("aria-selected", "true");
  fireEvent.click(files);
  expect(useDocuments.getState().find(a)?.text).toBe("alpha retained");
  expect(screen.getByRole("tab", { name: "a.ts" })).toBeVisible();
});

test("project switching keeps each dirty editor and ignores a late previous project's Git list", async () => {
  const { wire } = show();
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha"));
  type(screen.getByRole("textbox", { name: "코드 편집기" }), " dirty p");
  let finish!: (value: unknown) => void;
  wire.handlers["git.status"] = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  fireEvent.click(screen.getByRole("tab", { name: "변경" }));
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  act(() => useCurrentProject.getState().set("q"));
  fireEvent.click(await screen.findByRole("button", { name: "q.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("other project"));
  await act(async () =>
    finish({
      files: [{ path: "late-p.ts", indexStatus: "M", worktreeStatus: ".", oldPath: null, conflicted: false }],
      warnings: [],
    }),
  );
  expect(screen.queryByText("late-p.ts")).toBeNull();
  expect(screen.queryByRole("tab", { name: "a.ts" })).toBeNull();
  expect(useDocuments.getState().find(a)?.text).toBe("alpha dirty p");
  act(() => useCurrentProject.getState().set("p"));
  await screen.findByRole("tab", { name: "a.ts" });
  expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha dirty p");
});
test("file actions toggle hidden entries and always confirm deletion using the displayed revision", async () => {
  const { wire } = show();
  const rev = { hash: "hash", size: 5, mtimeNs: "1", ino: "2" };
  wire.handlers["files.stat"] = () => ({ key: a, kind: "file", rev });
  wire.handlers["files.delete"] = () => ({});
  await screen.findByRole("button", { name: "a.ts" });
  fireEvent.click(screen.getByRole("checkbox", { name: "숨김 파일" }));
  await waitFor(() => expect(wire.requests("files.tree").at(-1)).toMatchObject({ projectId: "p", showHidden: true }));
  fireEvent.contextMenu(await screen.findByRole("button", { name: "a.ts" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  const dialog = await screen.findByRole("dialog", { name: "파일 삭제" });
  await within(dialog).findByText("확인한 크기: 5 바이트");
  expect(wire.requests("files.delete")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(wire.requests("files.delete")).toEqual([{ key: a, expect: rev }]));
});
test("opening a location while viewing a diff reveals the editor even for the already active file", async () => {
  const { wire, router } = show();
  wire.handlers["git.status"] = () => ({
    files: [{ path: "a.ts", indexStatus: ".", worktreeStatus: "M", oldPath: null, conflicted: false }],
    warnings: [],
    expect: {
      state: { branch: "main", headOid: "a", upstream: null, upstreamOid: null },
      indexHash: "i",
      worktreeHash: "w",
    },
  });
  wire.handlers["git.diff"] = () => ({
    path: "a.ts",
    oldPath: null,
    staged: false,
    patch: "",
    hunks: [],
    fileOnly: true,
    expect: { fingerprint: "f" },
  });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(screen.getByRole("textbox", { name: "코드 편집기" })).toHaveTextContent("alpha"));
  fireEvent.click(screen.getByRole("tab", { name: "변경" }));
  fireEvent.click(
    await within(screen.getByRole("region", { name: "스테이징하지 않음" })).findByRole("button", { name: "a.ts" }),
  );
  await screen.findByRole("region", { name: "소스 변경 내용" });
  expect(screen.queryByRole("textbox", { name: "코드 편집기" })).toBeNull();
  expect(screen.getByRole("button", { name: "선택한 변경 · a.ts" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "false");
  await act(async () => {
    await router.navigate({ to: "/source", search: { root: "project:p", path: "a.ts", line: 1, column: 1 } });
  });
  expect(await screen.findByRole("textbox", { name: "코드 편집기" })).toBeVisible();
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "선택한 변경 · a.ts" })).toHaveAttribute("aria-pressed", "false");
});
test("quick open reveals a new search hit and the same dirty recent tab without moving its selection or scroll", async () => {
  const { wire } = show(true);
  const stream = vi.spyOn(wire.client, "openStream");
  stream.mockResolvedValueOnce({ streamId: 1, result: { streamId: 1 }, write() {}, end() {} });
  fireEvent.click(await screen.findByRole("button", { name: "커밋 기록" }));
  const trigger = screen.getByRole("button", { name: "빠른 열기 · Ctrl+P" });
  trigger.focus();
  fireEvent.click(trigger);
  const input = await screen.findByRole("textbox", { name: "파일 이름" });
  fireEvent.change(input, { target: { value: "a.ts" } });
  await waitFor(() => expect(stream).toHaveBeenCalledWith("search.query", expect.anything(), expect.anything()));
  const items = [{ ...a, title: null, line: null, snippet: a.path, rangesUtf16: [] }];
  const chunk = { scope: "files", rev: "1", done: true, truncated: false, items };
  act(() => stream.mock.calls[0]![2].onData(new TextEncoder().encode(`${JSON.stringify(chunk)}\n`), () => {}));
  fireEvent.keyDown(input, { key: "Enter" });
  const editor = await screen.findByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(editor).toHaveTextContent("alpha"));
  expect(trigger).toHaveFocus();
  type(editor, " unsaved");
  const view = EditorView.findFromDOM(editor)!;
  act(() => view.dispatch({ selection: { anchor: 1, head: 4 } }));
  view.scrollDOM.scrollTop = 107;
  view.scrollDOM.scrollLeft = 13;
  fireEvent.scroll(view.scrollDOM);
  fireEvent.click(screen.getByRole("button", { name: "줄별 변경 기록" }));
  expect(editor).not.toBeVisible();
  fireEvent.click(trigger);
  fireEvent.click(await screen.findByRole("option", { name: a.path }));
  await waitFor(() => expect(editor).toBeVisible());
  expect(trigger).toHaveFocus();
  expect(view.state.selection.main).toMatchObject({ anchor: 1, head: 4 });
  expect([view.scrollDOM.scrollTop, view.scrollDOM.scrollLeft]).toEqual([107, 13]);
  expect(useDocuments.getState().find(a)).toMatchObject({ text: "alpha unsaved", state: "Dirty" });
  expect(wire.requests("documents.claim")).toHaveLength(1);
  expect(wire.requests("documents.save")).toHaveLength(0);
});
test("quick open cancellation, a failed claim and background updates leave the current panel alone", async () => {
  const { wire } = show(true);
  wire.docs.failing.set("documents.claim", "files.not_found");
  const log = await screen.findByRole("button", { name: "커밋 기록" });
  fireEvent.click(log);
  const trigger = screen.getByRole("button", { name: "빠른 열기 · Ctrl+P" });
  act(() => useSource.setState({ recent: [a] }));
  fireEvent.click(trigger);
  fireEvent.keyDown(await screen.findByRole("textbox", { name: "파일 이름" }), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(log).toHaveAttribute("aria-pressed", "true");
  expect(wire.requests("documents.claim")).toHaveLength(0);
  fireEvent.click(trigger);
  fireEvent.click(await screen.findByRole("option", { name: a.path }));
  await waitFor(() => expect(useDocuments.getState().find(a)?.error).toBe("files.not_found"));
  expect(log).toHaveAttribute("aria-pressed", "true");
  wire.docs.failing.clear();
  await act(() => useSource.getState().open(b));
  await act(() => useDocuments.getState().settled());
  expect(useDocuments.getState().find(b)?.text).toBe("beta");
  expect(log).toHaveAttribute("aria-pressed", "true");
  const other = { root: "project:q", path: b.path };
  wire.docs.write(other, "other project");
  await act(() => useSource.getState().open(other, { reveal: true }));
  await act(() => useDocuments.getState().settled());
  expect(useDocuments.getState().find(other)?.text).toBe("other project");
  expect(log).toHaveAttribute("aria-pressed", "true");
});
test.each(["gone.ts", "link.ts"])("reconnect ignores a rejected quick open of %s", async (path) => {
  const key = { root: a.root, path };
  const tabs = [a, key].map((file) => ({ path: file.path, group: 0, pinned: true, active: file === a }));
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs, group: 0 } }));
  const { wire } = show(true);
  await waitFor(() => expect(useDocuments.getState().find(a)?.text).toBe("alpha"));
  const log = screen.getByRole("button", { name: "커밋 기록" });
  fireEvent.click(log);
  await act(() => useSource.getState().open(key, { reveal: true }));
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  wire.docs.write(key, "recreated");
  wire.handlers["files.stat"] = () => ({ key, kind: "file" });
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(useDocuments.getState().find(key)?.text).toBe("recreated"));
  expect(log).toHaveAttribute("aria-pressed", "true");
});
test.each([false, true])("커밋 기록 단추만 눌림 상태를 유지한다 (빠른 열기 대기 %s)", async (queued) => {
  show(queued);
  const log = await screen.findByRole("button", { name: "커밋 기록" });
  if (queued) {
    fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
    await waitFor(() => expect(useDocuments.getState().find(a)?.text).toBe("alpha"));
    await act(async () => {
      const pending = useSource.getState().open(b, { reveal: true });
      fireEvent.click(log);
      await pending;
      await useDocuments.getState().settled();
    });
    expect(useDocuments.getState().find(b)?.text).toBe("beta");
  } else fireEvent.click(log);
  await screen.findByRole("region", { name: "커밋 기록" });
  expect(log).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "false");
  for (const name of ["줄별 변경 기록", "작업 폴더 정리", "의존성 점검"])
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-pressed", "false");
  fireEvent.click(screen.getByRole("button", { name: "편집기" }));
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "true");
  expect(log).toHaveAttribute("aria-pressed", "false");
});
test("history blame cleanup dependencies and conflict tools are reachable for the selected project", async () => {
  const { wire } = show();
  wire.handlers["git.cleanup_candidates"] = () => [];
  wire.handlers["git.worktrees"] = () => [];
  wire.handlers["git.conflicts"] = () => [];
  wire.handlers["deps.list"] = () => ({ fingerprint: "locks", locks: [], dependencies: [] });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await screen.findByRole("textbox", { name: "코드 편집기" });
  fireEvent.click(screen.getByRole("button", { name: "커밋 기록" }));
  await screen.findByRole("region", { name: "커밋 기록" });
  await waitFor(() => expect(wire.requests("git.log")).toEqual([{ target: { projectId: "p" }, limit: 50, skip: 0 }]));
  fireEvent.click(screen.getByRole("button", { name: "줄별 변경 기록" }));
  await waitFor(() => expect(wire.requests("git.blame")).toEqual([{ target: { projectId: "p" }, path: "a.ts" }]));
  fireEvent.click(screen.getByRole("button", { name: "작업 폴더 정리" }));
  await screen.findByText("정리할 수 있는 대상이 없습니다.");
  fireEvent.click(screen.getByRole("button", { name: "의존성 점검" }));
  await screen.findByRole("region", { name: "의존성" });
  await waitFor(() => expect(wire.requests("deps.list")).toEqual([{ projectId: "p" }]));
  fireEvent.click(screen.getByRole("button", { name: "충돌 해결" }));
  await screen.findByRole("dialog", { name: "충돌 해결" });
  await screen.findByText("현재 충돌 파일이 없습니다.");
});
test("renders as a named section landmark instead of nesting a second main landmark", async () => {
  show();
  await screen.findByRole("button", { name: "a.ts" });
  expect(screen.queryByRole("main")).toBeNull();
  expect(screen.getByRole("region", { name: "소스 파일" }).tagName).toBe("SECTION");
});

test.each(["tab", "delete"])("the %s close decision cannot discard a successor's recovery", async (action) => {
  const { wire } = show();
  const id = JSON.stringify([a.root, a.path]);
  const baseRev = wire.docs.files.get(id)!.rev;
  wire.docs.journals.set(id, { origin: "previous", seq: 3, text: "first draft", baseRev });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(useDocuments.getState().find(a)?.recovery?.text).toBe("first draft"));
  if (action === "tab") fireEvent.click(screen.getByRole("button", { name: "a.ts 닫기" }));
  else {
    fireEvent.contextMenu(screen.getByRole("button", { name: "a.ts" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  }
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  const before = useDocuments.getState().find(a)!;
  await act(async () => {
    const other = await wire.docs.call("documents.take", { key: a, policy: { kind: "code" }, windowId: "other" });
    const leaseId = other.leaseId!;
    await wire.docs.call("documents.journal_drop", { key: a, leaseId, uptoSeq: 3, origin: "previous" });
    await wire.docs.call("documents.journal", { leaseId, seq: 4, text: "new draft", baseRev });
    await wire.docs.call("documents.release", { leaseId });
    wire.emit("documents.lease_lost", { key: a, leaseId: before.leaseId! });
    await useDocuments.getState().settled();
  });
  expect(useDocuments.getState().find(a)?.recovery?.text).toBe("new draft");
  await act(async () => {
    fireEvent.click(within(dialog).getByRole("button", { name: "복구본까지 버리기" }));
    await useDocuments.getState().settled();
  });
  expect(wire.requests("documents.journal_drop")).toHaveLength(0);
  expect(wire.docs.journals.get(id)?.text).toBe("new draft");
  expect(screen.getByRole("tab", { name: "a.ts" })).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "파일 삭제" })).toBeNull();
});

test("the folder of the file in the active editor tab is where a new shell starts", async () => {
  const nested = { root: "project:p", path: "src/deep/c.ts" };
  const { wire } = show(false, "/source?root=project%3Ap&path=src%2Fdeep%2Fc.ts");
  wire.docs.write(nested, "gamma");
  await screen.findByRole("article", { name: "파일 src/deep/c.ts" });
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/project/src/deep" }));
  fireEvent.click(screen.getByRole("button", { name: "src/deep/c.ts 닫기" }));
  await waitFor(() => expect(activeSource()).toBeUndefined());
});

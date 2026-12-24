import { EditorSelection, EditorState, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { activeSource } from "../../shell/startSource";
import { activePane, openPane, targetsIn } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { documentTarget, targetKey } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { noteKey, noteTarget } from "../notes/notePaths";
import { openFile } from "./openFile";
import { useSource } from "./store";
import { a, b, measureText, resetSource, show, type } from "./test-source";

beforeAll(measureText);
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetSource();
});

const layout = () => useWorkbench.getState().layout;
const shown = () => layout().tabs.flatMap((tab) => targetsIn(tab.root));
const paneKey = (path: string, root = "project:p") => targetKey(documentTarget({ root, path }));
const pane = (path: string, root?: string) =>
  document.querySelector<HTMLElement>(`[data-pane-target='${paneKey(path, root)}']`)!;
const editorIn = async (path: string) => {
  await waitFor(() => expect(pane(path)).not.toBeNull());
  return within(pane(path)).findByRole("textbox", { name: "코드 편집기" });
};
const viewIn = async (path: string) => EditorView.findFromDOM(await editorIn(path))!;
const tab = (name: string) => fireEvent.click(screen.getByRole("tab", { name }));
const open = (path: string, options?: Parameters<typeof openFile>[1]) =>
  act(() => void openFile({ root: "project:p", path }, options));
const views = () =>
  JSON.parse(localStorage.getItem("devbox.workspace.v1.views.p")!).data.files as Record<string, unknown>[];

interface Old {
  path: string;
  group?: number;
  active?: boolean;
  view?: { head: number; top: number; left: number };
}
/** The record of 1.0.5 of project p, with the source section as the one it last showed. */
function old(tabs: Old[], group = 0) {
  const rows = tabs.map(({ path, group = 0, active = false, view }) => ({ path, group, active, pinned: true, view }));
  localStorage.setItem("devbox.workspace.v1.files.p", JSON.stringify({ at: 10, data: { tabs: rows, group } }));
  localStorage.setItem("devbox.lastSection", "/source");
}
const restored = (options: Parameters<typeof show>[0] = {}) =>
  show({ area: true, restore: true, imported: true, ...options });

test("the two groups of 1.0.5 come back side by side with their cursors, checked and without language tools", async () => {
  old(
    [
      { path: "l1.ts" },
      { path: "l2.ts" },
      { path: "a.ts", active: true, view: { head: 3, top: 40, left: 5 } },
      { path: "r1.ts", group: 1 },
      { path: "b.ts", group: 1, active: true, view: { head: 2, top: 60, left: 0 } },
    ],
    1,
  );
  const { wire } = restored();
  await waitFor(async () => expect((await viewIn("a.ts")).state.doc.toString()).toBe("alpha"));
  await waitFor(async () => expect((await viewIn("b.ts")).state.doc.toString()).toBe("beta"));
  expect(layout().tabs[0]!.root).toMatchObject({ kind: "split", dir: "row" });
  expect(layout().tabs).toHaveLength(4);
  const [left, right] = [await viewIn("a.ts"), await viewIn("b.ts")];
  expect([left.state.selection.main.head, left.scrollDOM.scrollTop, left.scrollDOM.scrollLeft]).toEqual([3, 40, 5]);
  expect([right.state.selection.main.head, right.scrollDOM.scrollTop]).toEqual([2, 60]);
  expect(wire.requests("files.stat").map(({ key }) => key)).toEqual(expect.arrayContaining([a, b]));
  expect(wire.requests("files.stat")).toHaveLength(2);
  expect(wire.requests("documents.claim")).toHaveLength(2);
  expect(wire.requests("lsp.open")).toHaveLength(0);
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("documents.save")).toHaveLength(0);
  fireEvent.focus(await editorIn("a.ts"));
  expect(wire.requests("lsp.open")).toHaveLength(0);
  fireEvent.pointerDown(await editorIn("a.ts"));
  await waitFor(() => expect(wire.requests("lsp.open")).toHaveLength(1));
});

test("a restored file that is gone says so in its own pane only, and starts no language tools", async () => {
  old([
    { path: "gone.ts", active: true },
    { path: "a.ts", group: 1, active: true },
  ]);
  const { wire } = restored();
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  await waitFor(async () => expect((await viewIn("a.ts")).state.doc.toString()).toBe("alpha"));
  expect(within(pane("a.ts")).queryByText("저장된 파일을 다시 열 수 없습니다")).toBeNull();
  expect(wire.requests("documents.claim")).toHaveLength(1);
  expect(wire.requests("lsp.open")).toHaveLength(0);
});

test.each([
  ["gone.ts", false],
  ["link.ts", false],
  ["gone.ts", true],
  ["link.ts", true],
] as const)("never claims a missing or symbolic restored file (%s, linked %s)", async (path, linked) => {
  old([{ path, active: true }]);
  const { wire } = restored({ initial: linked ? `/source?root=project%3Ap&path=${path}&line=2` : "/source" });
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  expect(wire.requests("documents.claim")).toHaveLength(0);
  expect(wire.requests("files.create")).toHaveLength(0);
  fireEvent.click(within(pane(path)).getByRole("button", { name: "닫기" }));
  await waitFor(() => expect(shown()).toEqual([]));
  expect(views()).toEqual([]);
});

test.each([false, true])("a restored or linked caret cannot split an emoji (linked %s)", async (linked) => {
  old([{ path: "a.ts", active: true, view: { head: 1, top: 0, left: 0 } }]);
  restored({ initial: linked ? "/source?root=project%3Ap&path=a.ts&line=1&column=2" : "/source", textA: "😀b" });
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("😀b"));
  const view = await viewIn("a.ts");
  act(() => view.dispatch(view.state.replaceSelection("a")));
  expect(view.state.doc.toString()).toBe("a😀b");
});

test.each(["file", "symlink"])("opening a recreated %s again checks its missing restored pane", async (kind) => {
  const key = { ...a, path: "gone.ts" };
  old([{ path: key.path, active: true }]);
  const { wire } = restored();
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  wire.docs.write(key, "new file");
  wire.handlers["files.stat"] = () => ({ key, kind, readOnly: null, rev: { size: 8 } });
  open(key.path);
  await waitFor(() => expect(wire.requests("files.stat")).toHaveLength(2));
  if (kind === "file") {
    await waitFor(async () => expect(await editorIn(key.path)).toHaveTextContent("new file"));
    expect(wire.requests("documents.claim")).toHaveLength(1);
  } else {
    await screen.findByText("저장된 파일을 다시 열 수 없습니다");
    expect(wire.requests("documents.claim")).toHaveLength(0);
  }
  expect(wire.requests("lsp.open")).toHaveLength(0);
});

test.each(["gone.ts", "link.ts"])("reconnecting checks the restored pane of %s again", async (path) => {
  const key = { ...a, path };
  old([{ path, active: true }]);
  const { wire } = restored();
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  wire.docs.write(key, "recreated");
  wire.handlers["files.stat"] = () => ({ key, kind: "file" });
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(useDocuments.getState().find(key)?.text).toBe("recreated"));
});

test("renaming into a missing restored pane keeps exactly one editor, all edits and the undo history", async () => {
  const gone = { ...a, path: "gone.ts" };
  old([
    { path: gone.path, group: 1, active: true },
    { path: a.path, active: true },
  ]);
  const { wire } = restored();
  await screen.findByText("저장된 파일을 다시 열 수 없습니다");
  const source = await editorIn("a.ts");
  await waitFor(() => expect(source).toHaveTextContent("alpha"));
  type(source, " draft");
  const id = useDocuments.getState().find(a)!.id;
  act(() => useDocuments.getState().dispatch(id, { type: "moved", to: gone }));
  await waitFor(() => expect(shown()).toEqual([documentTarget(gone)]));
  const editor = await editorIn("gone.ts");
  expect(screen.getAllByRole("textbox", { name: "코드 편집기" })).toEqual([editor]);
  type(editor, " one");
  expect(useDocuments.getState().find(gone)).toMatchObject({ id, text: "alpha draft one" });
  fireEvent.keyDown(editor, { key: "z", code: "KeyZ", ctrlKey: true });
  expect(useDocuments.getState().find(gone)?.text).toBe("alpha draft");
  expect(wire.requests("documents.claim")).toHaveLength(1);
  expect(wire.requests("documents.save")).toHaveLength(0);
});

test("window close cancellation restores the cursor for the new document instance", async () => {
  show({ area: true, restore: true });
  open("a.ts");
  const input = await editorIn("a.ts");
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  const before = useDocuments.getState().find(a)!.id;
  act(() => EditorView.findFromDOM(input)!.dispatch({ selection: { anchor: 4 } }));
  await act(async () => expect(await useDocuments.getState().prepareWindowClose()).toBe(true));
  await act(async () => {
    useDocuments.getState().cancelWindowClose();
    await useDocuments.getState().settled();
  });
  expect(useDocuments.getState().find(a)?.id).not.toBe(before);
  await waitFor(() => expect(input).toHaveTextContent("alpha"));
  expect(EditorView.findFromDOM(input)!.state.selection.main.head).toBe(4);
});

test("a pane drawn again keeps the selections, the text and the undo history of its file", async () => {
  show({ area: true });
  open("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  type(await editorIn("a.ts"), " one");
  const view = await viewIn("a.ts");
  act(() => {
    view.dispatch({ effects: StateEffect.appendConfig.of(EditorState.allowMultipleSelections.of(true)) });
    view.dispatch({ selection: EditorSelection.create([EditorSelection.range(0, 1), EditorSelection.range(2, 4)]) });
  });
  open("b.ts");
  await waitFor(async () => expect(await editorIn("b.ts")).toHaveTextContent("beta"));
  tab("a.ts");
  const next = await editorIn("a.ts");
  await waitFor(() => expect(next).toHaveTextContent("alpha one"));
  expect(EditorView.findFromDOM(next)!.state.selection.ranges.map((r) => [r.from, r.to])).toEqual([
    [0, 1],
    [2, 4],
  ]);
  fireEvent.keyDown(next, { key: "z", code: "KeyZ", ctrlKey: true });
  expect(useDocuments.getState().find(a)?.text).toBe("alpha");
});

test("a burst of cursor and scroll events persists just the final position on page hide", async () => {
  show({ area: true, restore: true });
  open("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  const view = await viewIn("a.ts");
  const name = "devbox.workspace.v1.views.p";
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
  expect(views()[0]).toEqual({ path: "a.ts", head: 1, top: 120, left: 17 });
  expect(localStorage.getItem(name)).not.toContain("alpha");
  fireEvent(window, new Event("pagehide"));
  expect(count()).toBe(1);
});

test("a restored cursor is clamped to a shorter text, with both scroll offsets", async () => {
  old([{ path: "a.ts", active: true, view: { head: 900, top: 105, left: 26 } }]);
  const { wire } = restored();
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  const view = await viewIn("a.ts");
  expect(view.state.selection.main.head).toBe(5);
  expect([view.scrollDOM.scrollTop, view.scrollDOM.scrollLeft]).toEqual([105, 26]);
  expect(wire.requests("documents.save")).toHaveLength(0);
  expect(wire.requests("lsp.open")).toHaveLength(0);
});

test("a deep link overrides restoration exactly once, keeping later manual cursor movement", async () => {
  old([{ path: "a.ts", active: true, view: { head: 4, top: 90, left: 27 } }]);
  restored({ initial: "/source?root=project%3Ap&path=a.ts&line=1&column=2" });
  await waitFor(async () => expect((await viewIn("a.ts")).state.selection.main.head).toBe(1));
  act(() => EditorView.findFromDOM(pane("a.ts").querySelector(".cm-editor")!)!.dispatch({ selection: { anchor: 3 } }));
  open("b.ts");
  await waitFor(async () => expect(await editorIn("b.ts")).toHaveTextContent("beta"));
  tab("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  const view = await viewIn("a.ts");
  expect(view.state.selection.main.head).toBe(3);
  expect([view.scrollDOM.scrollTop, view.scrollDOM.scrollLeft]).toEqual([0, 0]);
});

test("files of one name are told apart by their project, and in one project by their folder", async () => {
  const { wire } = show({ area: true });
  for (const [root, path] of [
    ["project:p", "src/index.ts"],
    ["project:q", "src/index.ts"],
    ["project:p", "a/index.ts"],
    ["project:p", "b/index.ts"],
  ] as const) {
    wire.docs.write({ root, path }, path);
    act(() => void openFile({ root, path }));
  }
  act(() => void closeTargets([paneKey("a/index.ts"), paneKey("b/index.ts")]));
  await waitFor(() => expect(screen.getByRole("tab", { name: "index.ts · owned" })).toBeInTheDocument());
  expect(screen.getByRole("tab", { name: "index.ts · other" })).toBeInTheDocument();
  open("a/index.ts");
  open("b/index.ts");
  expect(screen.getByRole("tab", { name: "index.ts · owned · a" })).toBeInTheDocument();
  expect(screen.getByRole("tab", { name: "index.ts · owned · b" })).toBeInTheDocument();
  expect(pane("b/index.ts")).toHaveAccessibleName("index.ts · owned");
});

test("a renamed file takes its cursor and text along, and a new file under the old name starts anew", async () => {
  const { wire } = show({ area: true, restore: true });
  open("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  type(await editorIn("a.ts"), " mine");
  const view = await viewIn("a.ts");
  act(() => view.dispatch({ selection: { anchor: 4 } }));
  const to = { root: "project:p", path: "c.ts" };
  act(() => {
    wire.docs.move(a, to);
    wire.emit("documents.moved", { from: a, to });
  });
  await waitFor(() => expect(shown()).toEqual([documentTarget(to)]));
  wire.docs.write(a, "new");
  open("a.ts");
  await waitFor(async () => expect((await viewIn("a.ts")).state.doc.toString()).toBe("new"));
  expect((await viewIn("a.ts")).state.selection.main.head).toBe(0);
  expect(shown()).toHaveLength(2);
  tab("c.ts");
  await waitFor(async () => expect(await editorIn("c.ts")).toHaveTextContent("alpha mine"));
  expect((await viewIn("c.ts")).state.selection.main.head).toBe(4);
  fireEvent(window, new Event("pagehide"));
  expect(views().find((row) => row.path === "c.ts")).toMatchObject({ head: 4 });
  expect(useSource.getState().recent.map((key) => key.path)).toEqual(["c.ts", "a.ts"]);
});

test.each(
  ["a branch switch", "the list"].flatMap((how) =>
    ["초안 유지", "버림", "저장"].map((choice) => [how, choice] as const),
  ),
)("a file deleted by %s asks once when its pane closes, and after [%s] the pane goes", async (how, choice) => {
  const { wire } = show({ area: true });
  open("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  if (how === "the list") {
    wire.handlers["files.stat"] = () => ({ key: a, kind: "file", rev: { hash: "h", size: 5 } });
    wire.handlers["files.delete"] = () => ({});
    fireEvent.contextMenu(await screen.findByRole("button", { name: "a.ts" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
    const confirm = await screen.findByRole("dialog", { name: "파일 삭제" });
    await within(confirm).findByText("확인한 크기: 5 바이트");
    fireEvent.click(within(confirm).getByRole("button", { name: "삭제" }));
    await waitFor(() => expect(wire.requests("files.delete")).toHaveLength(1));
  }
  act(() => {
    wire.docs.files.delete(keyId(a));
    wire.emit("documents.changed", { key: a, rev: null });
  });
  await waitFor(() => expect(useDocuments.getState().find(a)?.state).toBe("Orphaned"));
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([paneKey("a.ts")]);
  });
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  fireEvent.click(within(dialog).getByRole("button", { name: choice }));
  await act(async () => expect(await closing).toBe(true));
  await act(() => useDocuments.getState().settled());
  expect(shown()).toEqual([]);
  expect(screen.queryByText("닫지 못한 문서가 있습니다")).toBeNull();
  // Only [저장] makes the file again.
  expect(wire.docs.files.has(keyId(a))).toBe(choice === "저장");
});

test("an edited preview tab stays, asks before it closes and keeps everything on [취소]", async () => {
  show({ area: true });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  type(await editorIn("a.ts"), " draft");
  const view = await viewIn("a.ts");
  act(() => view.dispatch({ selection: { anchor: 2 } }));
  fireEvent.click(screen.getByRole("button", { name: "b.ts" }));
  await waitFor(async () => expect(await editorIn("b.ts")).toHaveTextContent("beta"));
  expect(shown()).toHaveLength(2);
  tab("a.ts");
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets([paneKey("a.ts")]);
  });
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  await act(async () => expect(await closing).toBe(false));
  expect((await viewIn("a.ts")).state.selection.main.head).toBe(2);
  expect(await editorIn("a.ts")).toHaveTextContent("alpha draft");
  // Closing the window asks too while the edited file is in a hidden tab.
  tab("b.ts");
  const ask = vi.fn(async () => undefined);
  await act(async () => expect(await useDocuments.getState().prepareWindowClose(ask)).toBe(false));
  expect(ask).toHaveBeenCalledTimes(1);
});

test("two edited files and a note closed together all stay on [취소]", async () => {
  const { wire } = show({ area: true });
  wire.docs.write(noteKey("n.md"), "body");
  for (const path of ["a.ts", "b.ts"]) {
    open(path);
    await waitFor(async () => expect(await editorIn(path)).toHaveTextContent(path === "a.ts" ? "alpha" : "beta"));
    type(await editorIn(path), " draft");
  }
  act(() => void openTarget(noteTarget("n.md")));
  await waitFor(() => expect(useDocuments.getState().find(noteKey("n.md"))?.state).toBe("Clean"));
  const before = shown();
  let closing!: Promise<boolean>;
  act(() => {
    closing = closeTargets(before.map(targetKey));
  });
  const dialog = await screen.findByRole("dialog", { name: "저장하지 않은 파일" });
  fireEvent.click(within(dialog).getByRole("button", { name: "취소" }));
  await act(async () => expect(await closing).toBe(false));
  expect(shown()).toEqual(before);
  expect(useDocuments.getState().find(noteKey("n.md"))?.state).toBe("Clean");
});

test("the pane menu of a file and of a note can put it in a window of its own", async () => {
  const opened = vi.spyOn(window, "open").mockReturnValue(null);
  const { wire } = show({ area: true });
  wire.docs.write(noteKey("n.md"), "body");
  // In a split every pane has its head.
  open("a.ts");
  act(() => void openTarget(noteTarget("n.md"), { place: "right" }));
  for (const [title, path] of [
    ["a.ts", "/popout/code/"],
    ["n", "/popout/note/"],
  ]) {
    await userEvent.click(await screen.findByRole("button", { name: `${title} 칸 메뉴` }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^새 창으로/ }));
    await waitFor(() => expect(opened.mock.calls.at(-1)?.[0]).toContain(path));
  }
});

test("the folder of the file in the active pane is where a new shell starts", async () => {
  const key = { root: "project:p", path: "src/deep/c.ts" };
  const { wire } = show({ area: true });
  wire.docs.write(key, "gamma");
  act(() => void openFile(key));
  await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/owned/project/src/deep" }));
  await act(async () => void (await closeTargets([paneKey(key.path)])));
  await waitFor(() => expect(activeSource()).not.toMatchObject({ path: "/owned/project/src/deep" }));
});

test("the last file of a project the user was in heads the recent files", async () => {
  show({ area: true });
  await screen.findByRole("button", { name: "a.ts" });
  open("a.ts");
  open("b.ts");
  act(() => void openTarget({ kind: "terminal", id: "s" }));
  expect(useSource.getState().recent).toEqual([b, a]);
  tab("a.ts");
  expect(useSource.getState().recent).toEqual([a, b]);
  expect(activePane(layout())).toEqual(documentTarget(a));
});

test("a restored file asked for in another pane of a split is claimed only once it was checked", async () => {
  // A saved layout in which the file is in a tab that was never drawn.
  changeLayout((now) => openPane(now, documentTarget(a), { place: "tab", show: false }));
  changeLayout((now) => openPane(now, documentTarget(b), { place: "tab", show: true }));
  const { wire } = show({ area: true });
  await waitFor(async () => expect(await editorIn("b.ts")).toHaveTextContent("beta"));
  expect(wire.requests("files.stat").map(({ key }) => key)).toEqual([b]);
  open("a.ts");
  await waitFor(async () => expect(await editorIn("a.ts")).toHaveTextContent("alpha"));
  expect(wire.requests("files.stat").map(({ key }) => key)).toEqual([b, a]);
});

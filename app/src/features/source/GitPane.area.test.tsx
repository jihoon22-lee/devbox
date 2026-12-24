import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { useCommands } from "../../shell/commands";
import { activePane, targetsIn } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { useDocuments } from "../documents/store";
import { useCurrentProject } from "../projects/store";
import { useGitTools } from "./gitTools";
import { useSource } from "./store";
import { a, b, changed, measureText, resetSource, show, type } from "./test-source";

beforeAll(measureText);
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetSource();
});
const layout = () => useWorkbench.getState().layout;
const targets = () => layout().tabs.flatMap((tab) => targetsIn(tab.root));
const source = (projectId: string) => ({ kind: "source", projectId }) as const;
const pane = (name = "owned") => screen.getByRole("region", { name: `Git 도구 · ${name}` });
const editorOf = (name?: string) => within(pane(name)).findByRole("textbox", { name: "코드 편집기" });
const list = () => within(screen.getByRole("navigation", { name: "소스 탐색" }));
const tab = (name: string) => fireEvent.click(screen.getByRole("tab", { name }));
const scope = (id: string | undefined) => act(() => useCurrentProject.getState().set(id));
const elsewhere = () => act(() => void openTarget({ kind: "empty", id: "other" }, { fill: false }));
const back = () => act(() => void openTarget(source("p")));
const changeRow = async (name: string) =>
  within(await list().findByRole("region", { name: "스테이징하지 않음" })).findByRole("button", { name });

test("alpha's diff stays when the scope turns to beta, whose change opens a second pane", async () => {
  const { wire } = show({ area: true });
  wire.handlers["git.status"] = (params) =>
    changed({ path: (params.target as { projectId: string }).projectId === "q" ? "q.ts" : "a.ts" });
  await screen.findByRole("button", { name: "a.ts" });
  tab("변경");
  fireEvent.doubleClick(await changeRow("a.ts"));
  await screen.findByRole("region", { name: "소스 변경 내용" });
  scope("q");
  await screen.findByRole("button", { name: "q.ts" });
  expect(within(pane()).getByRole("button", { name: "선택한 변경 · a.ts" })).toHaveAttribute("aria-pressed", "true");
  expect(targets()).toEqual([source("p")]);
  tab("변경");
  fireEvent.click(await changeRow("q.ts"));
  expect(targets()).toEqual([source("p"), source("q")]);
  await within(pane("other")).findByRole("button", { name: "선택한 변경 · q.ts" });
  back();
  expect(within(pane()).getByRole("button", { name: "선택한 변경 · a.ts" })).toHaveAttribute("aria-pressed", "true");
  await screen.findByRole("region", { name: "소스 변경 내용" });
});

test("the conflict file and the side chosen in it stay after a visit to another tab", async () => {
  const { wire } = show({ area: true });
  wire.handlers["git.status"] = () => changed(...["a.ts", "c.ts", "d.ts"].map((path) => ({ path, conflicted: true })));
  wire.handlers["git.conflicts"] = () => ["a.ts", "c.ts", "d.ts"].map((path) => ({ path }));
  wire.handlers["git.conflict_preview"] = ({ path }) => ({
    base: "base",
    ours: `ours ${path}`,
    theirs: `theirs ${path}`,
    merged: `markers ${path}`,
    textSupported: true,
    labels: { base: "base", ours: "main", theirs: "side", rebase: false },
    token: { target: { projectId: "p" }, path, worktreeHash: "h", stageOids: ["a", "b", "c"], identity: "i" },
  });
  await screen.findByRole("button", { name: "a.ts" });
  tab("변경");
  const conflicts = within(await list().findByRole("region", { name: "충돌" }));
  fireEvent.doubleClick(await conflicts.findByRole("button", { name: "c.ts" }));
  const merge = () => within(within(pane()).getByRole("region", { name: "충돌 해결" }));
  const resolution = () =>
    EditorView.findFromDOM(merge().getByRole("textbox", { name: "해결안" }))!.state.doc.toString();
  await waitFor(() => expect(resolution()).toBe("markers c.ts"));
  fireEvent.click(merge().getByRole("button", { name: "a.ts" }));
  await waitFor(() => expect(resolution()).toBe("markers a.ts"));
  fireEvent.click(merge().getByRole("button", { name: "그쪽" }));
  elsewhere();
  expect(screen.queryByRole("region", { name: "충돌 해결" })).toBeNull();
  back();
  await waitFor(() => expect(resolution()).toBe("theirs a.ts"));
  // Choosing a change in the list shows that file, whatever was chosen inside the panel before.
  fireEvent.click(await conflicts.findByRole("button", { name: "d.ts" }));
  await waitFor(() => expect(resolution()).toBe("markers d.ts"));
});

test("one press on a change previews and keeps the focus in the list; two keep the tab and take it", async () => {
  const { wire } = show({ area: true });
  let calls = 0;
  wire.handlers["git.status"] = () => (++calls > 1 ? new Promise(() => {}) : changed({ path: "a.ts" }));
  await screen.findByRole("button", { name: "a.ts" });
  tab("변경");
  const row = await changeRow("a.ts");
  row.focus();
  fireEvent.click(row);
  await screen.findByRole("region", { name: "소스 변경 내용" });
  expect(layout().tabs.map((tab) => !!tab.preview)).toEqual([true]);
  expect(row).toHaveFocus();
  fireEvent.click(list().getByRole("button", { name: "변경 목록 새로고침" }));
  await waitFor(() => expect(calls).toBeGreaterThan(1));
  // jsdom leaves the focus on a disabled button, Chromium does not: the state is what counts.
  expect(row).toBeEnabled();
  fireEvent.doubleClick(row);
  expect(layout().tabs.map((tab) => !!tab.preview)).toEqual([false]);
  await waitFor(() => expect(pane()).toHaveFocus());
});

test.each([
  ["another project", "q"],
  ["every project", undefined],
])("the pane's quick open searches its own project while the scope is %s", async (_name, other) => {
  const { wire } = show({ area: true });
  const stream = vi.spyOn(wire.client, "openStream");
  stream.mockResolvedValueOnce({ streamId: 1, result: { streamId: 1 }, write() {}, end() {} });
  fireEvent.click(await screen.findByRole("button", { name: "Git 도구" }));
  scope(other);
  fireEvent.click(within(pane()).getByRole("button", { name: "빠른 열기 · Ctrl+P" }));
  const input = await screen.findByRole("textbox", { name: "파일 이름" });
  fireEvent.change(input, { target: { value: "a.ts" } });
  await waitFor(() => expect(stream).toHaveBeenCalled());
  expect(stream.mock.calls[0]![1]).toMatchObject({ projectIds: ["p"] });
  const items = [{ ...a, title: null, line: null, snippet: a.path, rangesUtf16: [] }];
  const chunk = { scope: "files", rev: "1", done: true, truncated: false, items };
  act(() => stream.mock.calls[0]![2].onData(new TextEncoder().encode(`${JSON.stringify(chunk)}\n`), () => {}));
  fireEvent.keyDown(input, { key: "Enter" });
  const editor = await editorOf();
  await waitFor(() => expect(editor).toHaveTextContent("alpha"));
  expect(targets()).toEqual([source("p")]);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("with no Git tools pane, a file of Ctrl+P is shown in one that is opened for it", async () => {
  const { router } = show({ area: true });
  await screen.findByRole("button", { name: "a.ts" });
  act(() => useSource.setState({ recent: [a] }));
  expect(targets()).toEqual([]);
  act(
    () =>
      void useCommands
        .getState()
        .list()
        .find((command) => command.id === "source.quickOpen")!
        .run(),
  );
  fireEvent.click(await screen.findByRole("option", { name: a.path }));
  const editor = await editorOf();
  await waitFor(() => expect(editor).toHaveTextContent("alpha"));
  await waitFor(() => expect(pane()).toHaveFocus());
  expect(router.state.location.pathname).toBe("/source");
});

test("with no Git tools pane, a new file is shown in the editor of one, whatever panel it was left on", async () => {
  const { wire } = show({ area: true });
  const key = { root: "project:p", path: "new.ts" };
  wire.handlers["files.create"] = () => {
    wire.docs.write(key, "made");
    return { key };
  };
  useGitTools.getState().update("p", { panel: "log" });
  fireEvent.click(await screen.findByRole("button", { name: "새 파일" }));
  fireEvent.change(screen.getByRole("textbox", { name: "파일 경로" }), { target: { value: "new.ts" } });
  fireEvent.click(screen.getByRole("button", { name: "만들기" }));
  await waitFor(async () => expect(await editorOf()).toHaveTextContent("made"));
  expect(within(pane()).getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "true");
  await waitFor(() => expect(pane()).toHaveFocus());
});

test("what was typed in a code tab stays over another pane and over closing the Git tools pane", async () => {
  show({ area: true });
  fireEvent.doubleClick(await screen.findByRole("button", { name: "a.ts" }));
  const editor = await editorOf();
  await waitFor(() => expect(editor).toHaveTextContent("alpha"));
  type(editor, " typed");
  elsewhere();
  await act(async () => void (await closeTargets(["empty:other"])));
  expect(await editorOf()).toHaveTextContent("alpha typed");
  await act(async () => void (await closeTargets(["source:p"])));
  expect(screen.queryByRole("textbox", { name: "코드 편집기" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Git 도구" }));
  expect(await editorOf()).toHaveTextContent("alpha typed");
  expect(useDocuments.getState().find(a)?.text).toBe("alpha typed");
  expect(useDocuments.getState().find(b)).toBeUndefined();
});

test("an address with a path opens it in that project's pane and leaves the scope", async () => {
  const { router } = show({ area: true });
  await screen.findByRole("button", { name: "a.ts" });
  useGitTools.getState().update("q", { panel: "log" });
  await act(() => router.navigate({ to: "/source", search: { root: "project:q", path: "q.ts", line: 1, column: 1 } }));
  await waitFor(async () => expect(await editorOf("other")).toHaveTextContent("other project"));
  expect(useCurrentProject.getState().id).toBe("p");
  expect(activePane(layout())).toEqual(source("q"));
  await act(() => router.navigate({ to: "/source", search: { root: "project:q" } as never }));
  await screen.findByRole("button", { name: "q.ts" });
  expect(useCurrentProject.getState().id).toBe("q");
  expect(targets()).toEqual([source("q")]);
});

test("the pane of a project that is gone says so and closes", async () => {
  show({ area: true });
  act(() => void openTarget(source("gone")));
  await screen.findByText("프로젝트를 찾을 수 없습니다");
  fireEvent.click(screen.getByRole("button", { name: "닫기" }));
  await waitFor(() => expect(targets()).toEqual([]));
});

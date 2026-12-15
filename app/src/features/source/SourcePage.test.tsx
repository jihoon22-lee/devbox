import { isolateHistory } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { DocumentCloseDialog } from "../documents/DocumentCloseDialog";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NotesSession } from "../notes/session";
import { NotesWire } from "../notes/test-wire";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { sourceSearch } from "./editor/location";
import { useSourceGit } from "./gitState";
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
  localStorage.clear();
  useSourceGit.setState({ entries: {}, confirmation: undefined });
});
const a = { root: "project:p", path: "a.ts" },
  b = { root: "project:p", path: "b.ts" };
function show(restore = false, initial = "/source") {
  const wire = new NotesWire();
  wire.docs.write(a, "alpha");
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
  useSource.setState({ layouts: new Map(), recent: [], locations: {}, quickOpen: false });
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
test("[커밋 기록]을 누르면 그 단추만 눌림이다", async () => {
  const { wire } = show();
  wire.handlers["git.log"] = () => [];
  await screen.findByRole("button", { name: "a.ts" });
  fireEvent.click(screen.getByRole("button", { name: "커밋 기록" }));
  await screen.findByRole("region", { name: "커밋 기록" });
  expect(screen.getByRole("button", { name: "커밋 기록" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "false");
  for (const name of ["줄별 변경 기록", "작업 폴더 정리", "의존성 점검"])
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-pressed", "false");
  fireEvent.click(screen.getByRole("button", { name: "편집기" }));
  expect(screen.getByRole("button", { name: "편집기" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "커밋 기록" })).toHaveAttribute("aria-pressed", "false");
});
test("history blame cleanup dependencies and conflict tools are reachable for the selected project", async () => {
  const { wire } = show();
  wire.handlers["git.log"] = () => [];
  wire.handlers["git.blame"] = () => [];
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

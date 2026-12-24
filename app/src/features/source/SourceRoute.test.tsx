import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { LIMITS, openPane, targetsIn } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { documentTarget } from "../../workbench/target";
import { useDocuments } from "../documents/store";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { SourceRoute } from "./SourceRoute";
import { a, b, changed, measureText, resetSource, show, type } from "./test-source";

beforeAll(measureText);
afterEach(() => {
  cleanup();
  resetSource();
});
const targets = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root));
const tab = (name: string) => fireEvent.click(screen.getByRole("tab", { name }));
const list = () => within(screen.getByRole("region", { name: "소스 파일" }));

async function setup(items: typeof projects) {
  useCurrentProject.setState({ id: undefined });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <SourceRoute />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items }));
}
test("shows_add_project_when_no_project_is_registered", async () => {
  await setup([]);
  expect(await screen.findByText("등록된 프로젝트가 없습니다")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "프로젝트 추가" })).toBeInTheDocument();
});
test("hides_add_project_when_projects_exist", async () => {
  await setup(projects);
  expect(screen.getByText("프로젝트를 선택하세요")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "프로젝트 추가" })).not.toBeInTheDocument();
});

test("source navigation exposes keyboard-selectable files changes and branches without losing dirty tabs", async () => {
  show({ area: true });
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

test("project switching keeps each dirty file pane and ignores a late previous project's Git list", async () => {
  const { wire } = show({ area: true });
  fireEvent.click(await screen.findByRole("button", { name: "a.ts" }));
  const editor = () => screen.getByRole("textbox", { name: "코드 편집기" });
  await waitFor(() => expect(editor()).toHaveTextContent("alpha"));
  type(editor(), " dirty p");
  let finish!: (value: unknown) => void;
  wire.handlers["git.status"] = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  tab("변경");
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  act(() => useCurrentProject.getState().set("q"));
  fireEvent.click(await screen.findByRole("button", { name: "q.ts" }));
  await waitFor(() => expect(editor()).toHaveTextContent("other project"));
  await act(async () => finish(changed({ path: "late-p.ts" })));
  expect(screen.queryByText("late-p.ts")).toBeNull();
  // The edited file keeps its tab: the next preview does not take its place.
  expect(targets().map((target) => "path" in target && target.path)).toEqual(["a.ts", "q.ts"]);
  tab("a.ts");
  expect(editor()).toHaveTextContent("alpha dirty p");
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
test("renders as a named section landmark instead of nesting a second main landmark", async () => {
  show();
  await screen.findByRole("button", { name: "a.ts" });
  expect(screen.queryByRole("main")).toBeNull();
  expect(screen.getByRole("region", { name: "소스 파일" }).tagName).toBe("SECTION");
});

test("the head of the list opens the Git tools of the project of the scope", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Git 도구" }));
  expect(targets()).toEqual([{ kind: "source", projectId: "p" }]);
});

test("a commit half written stays through another list and scope, and empties once committed", async () => {
  const { wire, router } = show();
  wire.handlers["git.status"] = () => changed();
  let fail = true;
  wire.handlers["git.commit"] = () => {
    if (fail) throw new RpcError("git.state_changed", { current: changed().expect.state });
    return {};
  };
  const message = () => screen.getByRole("textbox", { name: "커밋 메시지" });
  const amend = () => screen.getByRole("checkbox", { name: "마지막 커밋 수정(amend)" });
  await screen.findByRole("button", { name: "a.ts" });
  tab("변경");
  fireEvent.change(message(), { target: { value: "half" } });
  fireEvent.click(amend());
  await act(() => router.navigate({ to: "/agents" }));
  act(() => useCurrentProject.getState().set("q"));
  await act(() => router.navigate({ to: "/source" }));
  await screen.findByRole("button", { name: "q.ts" });
  tab("변경");
  expect(message()).toHaveValue("");
  expect(amend()).not.toBeChecked();
  act(() => useCurrentProject.getState().set("p"));
  await screen.findByRole("button", { name: "a.ts" });
  tab("변경");
  expect(message()).toHaveValue("half");
  expect(amend()).toBeChecked();
  const commit = () => list().getByRole("button", { name: "커밋" });
  await waitFor(() => expect(commit()).toBeEnabled());
  fireEvent.click(commit());
  await waitFor(() => expect(wire.requests("git.commit")).toHaveLength(1));
  await waitFor(() => expect(commit()).toBeEnabled());
  expect(message()).toHaveValue("half");
  fail = false;
  fireEvent.click(commit());
  await waitFor(() => expect(message()).toHaveValue(""));
  expect(amend()).not.toBeChecked();
});

test("a new branch name and a stash message stay through another list, and empty once used", async () => {
  const { wire, router } = show();
  wire.handlers["git.status"] = () => changed();
  for (const method of ["git.branches", "git.worktrees", "git.stash_list"]) wire.handlers[method] = () => [];
  let fail = true;
  for (const method of ["git.checkout", "git.stash"])
    wire.handlers[method] = () => {
      if (fail) throw new RpcError("git.state_changed", { current: changed().expect.state });
      return {};
    };
  const branch = () => screen.getByRole("textbox", { name: "새 브랜치 이름" });
  const stash = () => screen.getByRole("textbox", { name: "stash 설명" });
  const press = async (name: string) => {
    await waitFor(() => expect(screen.getByRole("button", { name })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name }));
  };
  const untracked = () => screen.getByRole("checkbox", { name: "추적하지 않는 파일 포함" });
  await screen.findByRole("button", { name: "a.ts" });
  tab("브랜치");
  fireEvent.change(branch(), { target: { value: "topic" } });
  fireEvent.change(stash(), { target: { value: "later" } });
  fireEvent.click(untracked());
  tab("파일");
  await act(() => router.navigate({ to: "/agents" }));
  await act(() => router.navigate({ to: "/source" }));
  await screen.findByRole("button", { name: "a.ts" });
  tab("브랜치");
  expect(branch()).toHaveValue("topic");
  expect(stash()).toHaveValue("later");
  expect(untracked()).toBeChecked();
  await press("만들고 전환");
  await waitFor(() => expect(wire.requests("git.checkout")).toHaveLength(1));
  await press("stash 만들기");
  await waitFor(() => expect(wire.requests("git.stash")).toHaveLength(1));
  expect(branch()).toHaveValue("topic");
  expect(stash()).toHaveValue("later");
  fail = false;
  await press("만들고 전환");
  await waitFor(() => expect(branch()).toHaveValue(""));
  await press("stash 만들기");
  await waitFor(() => expect(stash()).toHaveValue(""));
  expect(untracked()).not.toBeChecked();
  expect(wire.requests("git.stash").at(-1)).toMatchObject({ payload: { message: "later", includeUntracked: true } });
});

test("over the tab limit neither a listed file nor a new one is opened", async () => {
  const { wire } = show({ area: true });
  wire.handlers["files.create"] = ({ key }) => ({ key });
  await screen.findByRole("button", { name: "a.ts" });
  act(() => {
    for (let i = 0; i < LIMITS.tabs; i++) openTarget({ kind: "run", id: `r${i}` }, { show: "behind" });
  });
  fireEvent.click(screen.getByRole("button", { name: "a.ts" }));
  fireEvent.click(screen.getByRole("button", { name: "새 파일" }));
  fireEvent.change(screen.getByRole("textbox", { name: "파일 경로" }), { target: { value: "new.ts" } });
  fireEvent.click(screen.getByRole("button", { name: "만들기" }));
  await waitFor(() => expect(wire.requests("files.create")).toHaveLength(1));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await act(() => useDocuments.getState().settled());
  expect(useDocuments.getState().find(a)).toBeUndefined();
  expect(wire.requests("documents.claim")).toHaveLength(0);
  expect(targets()).toHaveLength(LIMITS.tabs);
});

test("a restored file deleted before it was ever drawn leaves no pane behind", async () => {
  changeLayout((now) => openPane(now, documentTarget(b), { place: "tab", show: false }));
  changeLayout((now) => openPane(now, documentTarget(a), { place: "tab", show: true }));
  const { wire } = show({ area: true });
  const rev = { hash: "hash", size: 5, mtimeNs: "1", ino: "2" };
  wire.handlers["files.stat"] = () => ({ key: b, kind: "file", rev });
  wire.handlers["files.delete"] = () => ({});
  fireEvent.contextMenu(await screen.findByRole("button", { name: "b.ts" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  const dialog = await screen.findByRole("dialog", { name: "파일 삭제" });
  await within(dialog).findByText("확인한 크기: 5 바이트");
  fireEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(targets()).toEqual([documentTarget(a)]));
  expect(wire.requests("files.delete")).toHaveLength(1);
});

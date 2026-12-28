import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { METHOD_INFO } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../../../ui";
import { FolderWire } from "../../folders/test-wire";
import { projects } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { child, group } from "../delegation/test-children";
import type { AgentTask } from "../model";
import { chatTask, conversation, task } from "../test-fixtures";
import { AgentActions } from "./AgentActions";

const LEFT =
  "작업의 터미널과 그 안에서 실행 중인 프로그램도 함께 끝납니다. 폴더와 파일은 그대로 남습니다: /home/u/notes";
const RUNNING = `실행 중인 도구를 끝냅니다. ${LEFT}`;
const ENDED = LEFT;
const folderTask: AgentTask = {
  ...task("a1", "idle"),
  title: "노트 정리",
  location: "managed",
  projectId: null,
  baseBranch: null,
  branch: null,
  worktreePath: null,
  workdir: "/home/u/notes",
};
beforeEach(() => useToasts.setState({ items: [] }));

async function show(item: AgentTask, sessionAlive = true) {
  const wire = new FolderWire();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        {/* A folder is offered for registration only once the tasks are read. */}
        <AgentDataProvider>
          <AgentActions task={item} sessionAlive={sessionAlive} />
        </AgentDataProvider>
      </RpcProvider>
    </TooltipProvider>,
  );
  await wire.answer("projects.list", { rev: "1", items: projects });
  await wire.answer("agents.list", { rev: "1", items: [item] });
  return wire;
}
async function menu() {
  await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
  return screen.findByRole("menu");
}
async function openEnd() {
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: "세션 끝내기" }));
  return screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
}
const confirm = (dialog: HTMLElement) => userEvent.click(within(dialog).getByRole("button", { name: "세션 끝내기" }));
const sent = (wire: FolderWire) => wire.requests("agents.close").map((request) => request.params);
const mutations = (wire: FolderWire) =>
  wire.sent
    .map((message) => message.method as keyof typeof METHOD_INFO | undefined)
    .filter((method) => method && METHOD_INFO[method]?.kind === "mutation");

test("ending a task whose tool runs names the folder, starts on [취소] and sends stopRunning", async () => {
  const wire = await show(folderTask);
  const dialog = await openEnd();
  expect(within(dialog).getByText(RUNNING)).toBeInTheDocument();
  expect(within(dialog).getByRole("button", { name: "취소" })).toHaveFocus();
  expect(sent(wire)).toEqual([]);
  await confirm(dialog);
  await waitFor(() => expect(sent(wire)).toEqual([{ id: "a1", stopRunning: true }]));
  await wire.answer("agents.close", { ...folderTask, state: "closed", closedHow: "ended" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(wire.requests("agents.discard_check")).toHaveLength(0);
});

test("an ended tool sends false, and tool_running asks again in the same dialog", async () => {
  const wire = await show({ ...folderTask, toolExited: true });
  const dialog = await openEnd();
  expect(within(dialog).getByText(ENDED)).toBeInTheDocument();
  await confirm(dialog);
  await waitFor(() => expect(sent(wire)).toEqual([{ id: "a1", stopRunning: false }]));
  const cancel = within(dialog).getByRole("button", { name: "취소" });
  // The request is out: [취소] cannot do anything until its answer.
  expect(cancel).toHaveAttribute("aria-disabled", "true");
  await wire.refuse("agents.close", "agents.tool_running");
  expect(await within(dialog).findByText(RUNNING)).toBeInTheDocument();
  expect(within(dialog).getByRole("alert")).toHaveTextContent("도구가 아직 실행 중입니다.");
  await waitFor(() => expect(cancel).toHaveFocus());
  expect(cancel).not.toHaveAttribute("aria-disabled", "true");
  expect(sent(wire)).toHaveLength(1);
  await confirm(dialog);
  await waitFor(() => expect(sent(wire)[1]).toEqual({ id: "a1", stopRunning: true }));
});

test("another refusal is shown in the dialog, which stays", async () => {
  const wire = await show(folderTask);
  const dialog = await openEnd();
  await confirm(dialog);
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  await wire.refuse("agents.close", "agents.operation_in_progress");
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("Git 작업");
});

test("a task in its project's folder with nothing of Git ends the same way", async () => {
  await show({ ...folderTask, location: "project", projectId: "a" });
  expect(await openEnd()).toHaveTextContent(RUNNING);
});

test("a project task whose base branch is gone ends through the same dialog", async () => {
  const wire = await show({ ...folderTask, location: "project", projectId: "a", baseBranch: "feat-x" });
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: "세션 끝내기" }));
  await wire.sends("agents.discard_check");
  await wire.refuse("agents.discard_check", "agents.no_base_branch");
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
  await confirm(dialog);
  await waitFor(() => expect(sent(wire)).toEqual([{ id: "a1", stopRunning: true }]));
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test("a task without a base branch has no test, reflect, merge or PR", async () => {
  await show({ ...folderTask, location: "project", projectId: "a", branch: "x", worktreePath: "/home/u/notes" });
  expect(screen.queryByRole("button", { name: /기준 반영|병합|PR 만들기/ })).toBeNull();
  expect(screen.queryByText("테스트 설정 필요")).toBeNull();
  expect(within(await menu()).queryByRole("menuitem", { name: "테스트 실행" })).toBeNull();
});

test.each(["managed", "directory"] as const)(
  "[프로젝트로 등록] registers a %s task's folder and changes nothing of the task",
  async (location) => {
    const wire = await show({ ...folderTask, location });
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "프로젝트로 등록" }));
    await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
    expect(wire.request("projects.add").params).toEqual({ path: "/home/u/notes" });
    await act(async () =>
      wire.reply("projects.add", { id: "n", name: "notes", path: "/home/u/notes", favorite: false, addedMs: 3 }),
    );
    expect(mutations(wire)).toEqual(["projects.add"]);
  },
);

test("a folder that is already a project's is not offered for registration", async () => {
  await show({ ...folderTask, workdir: "/fixture/devbox/sub" });
  expect(within(await menu()).queryByRole("menuitem", { name: "프로젝트로 등록" })).toBeNull();
});

test("a task with a work folder is not offered for registration", async () => {
  await show({ ...task("a1", "idle"), workdir: "/home/u/notes" });
  expect(within(await menu()).queryByRole("menuitem", { name: "프로젝트로 등록" })).toBeNull();
});

test("closing_a_parent_says_that_children_go_on", async () => {
  const wire = await show({
    ...chatTask("a1"),
    title: folderTask.title,
    location: "managed",
    projectId: null,
    branch: null,
    baseBranch: null,
    worktreePath: null,
  });
  const dialog = await openEnd();
  expect(dialog).not.toHaveTextContent("계속 실행됩니다");
  expect(within(dialog).getByRole("button", { name: "세션 끝내기" })).toBeDisabled();
  expect(within(dialog).getByRole("button", { name: "취소" })).toBeEnabled();
  await confirm(dialog);
  expect(sent(wire)).toHaveLength(0);
  await wire.answer("agents.conversation", conversation("a1", { delegates: true }));
  await confirm(dialog);
  expect(sent(wire)).toHaveLength(0);
  await wire.refuse("agents.children", "internal");
  await userEvent.click(await within(dialog).findByRole("button", { name: "다시 확인" }));
  await wire.answer("agents.children", group(child(), child("waiting", 2), child("inTerminal", 3)), 2);
  await waitFor(() =>
    expect(dialog).toHaveTextContent("맡긴 작업 2개는 계속 실행됩니다. 멈추려면 먼저 [모두 중단]을 누르세요."),
  );
});

test("a missing worktree leaves the branch and record and offers only session end", async () => {
  const item = { ...task("a1", "idle"), title: "노트 정리" };
  const wire = await show(item);
  await wire.refuse("agents.rebase_status", "agents.worktree_gone");
  expect(screen.queryByRole("button", { name: "병합" })).toBeNull();
  const actions = within(await menu());
  expect(actions.queryByRole("menuitem", { name: "검토 시작" })).toBeNull();
  expect(actions.getByRole("menuitem", { name: "세션 끝내기" })).toBeVisible();
  await userEvent.keyboard("{Escape}");
  const notice = await screen.findByText(/지금 이 위치에 작업 폴더가 없습니다/);
  expect(notice).toHaveTextContent(/다른 디스크.*연결이 끊겼을 수 있습니다.*먼저 연결/);
  await userEvent.click(screen.getByRole("button", { name: "세션 끝내기" }));
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
  expect(dialog).toHaveAccessibleDescription(
    /지금 이 위치에 작업 폴더가 없습니다.*다른 디스크.*먼저 연결.*agent\/a1.*Git 등록.*기록.*남습니다/,
  );
  await confirm(dialog);
  expect((await wire.sends("agents.close")).params).toEqual({ id: "a1", stopRunning: true });
  expect(mutations(wire)).toEqual(["agents.close"]);
});

test("a worktree lost after opening the menu switches discard to session end", async () => {
  const item = { ...task("a1", "idle"), title: "노트 정리" };
  const wire = await show(item);
  await wire.answer("agents.rebase_status", { owned: false, files: [] });
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: "폐기" }));
  await wire.sends("agents.discard_check");
  await wire.refuse("agents.discard_check", "agents.worktree_gone");
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
  expect(dialog).toHaveAccessibleDescription(/작업 폴더가 없습니다.*agent\/a1/);
  await confirm(dialog);
  expect((await wire.sends("agents.close")).params).toEqual({ id: "a1", stopRunning: true });
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test.each(["project", "worktree"] as const)(
  "a %s with no comparable Git history can end only after a non-deleting confirmation",
  async (location) => {
    const worktree = location === "worktree";
    const item: AgentTask = worktree
      ? { ...task("a1", "idle"), title: "노트 정리" }
      : { ...folderTask, location, projectId: "a", baseBranch: "main" };
    const wire = await show(item);
    if (worktree) await wire.answer("agents.rebase_status", { owned: false, files: [] });
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: worktree ? "폐기" : "세션 끝내기" }));
    await wire.sends("agents.discard_check");
    await wire.refuse("agents.discard_check", "agents.no_base_branch");
    const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
    expect(dialog).toHaveAccessibleDescription(/Git.*폴더와 파일.*그대로/);
    expect(dialog).not.toHaveAccessibleDescription(/작업 폴더가 없습니다/);
    expect(mutations(wire)).toEqual([]);
    expect(within(dialog).getByRole("button", { name: "취소" })).toHaveFocus();
    await confirm(dialog);
    const request = { id: "a1", stopRunning: true };
    expect((await wire.sends("agents.close")).params).toEqual(worktree ? { ...request, missingGit: true } : request);
    expect(mutations(wire)).toEqual(["agents.close"]);
    expect(wire.requests("projects.trust_preview")).toHaveLength(0);
    expect(wire.requests("projects.trust_approve")).toHaveLength(0);
  },
);

test("a valid discard still requires a successful trust check before deletion can be offered", async () => {
  const wire = await show({ ...task("a1", "idle"), title: "노트 정리" });
  await wire.answer("agents.rebase_status", { owned: false, files: [] });
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: "폐기" }));
  await wire.answer("agents.discard_check", { headOid: "h1", unmergedCommits: 0, dirtyFiles: 0, fingerprint: "f" });
  await wire.sends("projects.trust_preview");
  expect(screen.getByRole("button", { name: "작업 폴더와 브랜치 삭제" })).toBeDisabled();
  await wire.refuse("projects.trust_preview", "internal");
  expect(screen.queryByRole("button", { name: "작업 폴더와 브랜치 삭제" })).toBeNull();
  expect(mutations(wire)).toEqual([]);
});

async function discardAfterReview(code: string, project = false) {
  const item: AgentTask = project
    ? { ...folderTask, location: "project", projectId: "a", baseBranch: "main" }
    : { ...task("a1", "idle"), title: "노트 정리" };
  const wire = await show(item);
  if (!project) await wire.answer("agents.rebase_status", { owned: false, files: [] });
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: project ? "세션 끝내기" : "폐기" }));
  await wire.answer("agents.discard_check", { headOid: "h1", unmergedCommits: 0, dirtyFiles: 0, fingerprint: "f" });
  await wire.answer("projects.trust_preview", { requiresApproval: false, approved: false });
  await userEvent.click(screen.getByRole("button", { name: project ? "세션 끝내기" : "작업 폴더와 브랜치 삭제" }));
  const { id } = await wire.sends("agents.discard");
  await act(async () => wire.deliver({ type: "response", id, error: { code }, diagnosticId: "discard-1" }));
  return wire;
}

test.each(["agents.not_repo", "agents.unsafe_worktree", "internal"])(
  "a stale discard refused with %s needs fresh consent for a non-deleting end",
  async (code) => {
    const project = code === "internal";
    const wire = await discardAfterReview(code, project);
    await wire.sends("agents.discard_check", 2);
    await wire.refuse("agents.discard_check", "agents.no_base_branch");
    const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
    expect(dialog).toHaveAccessibleDescription(/Git.*폴더와 파일.*그대로/);
    expect(within(dialog).getByRole("button", { name: "취소" })).toHaveFocus();
    expect(mutations(wire)).toEqual(["agents.discard"]);
    expect(wire.requests("projects.trust_preview")).toHaveLength(1);
    await confirm(dialog);
    const request = { id: "a1", stopRunning: true };
    expect((await wire.sends("agents.close")).params).toEqual(project ? request : { ...request, missingGit: true });
    expect(mutations(wire)).toEqual(["agents.discard", "agents.close"]);
  },
);

test("a stale discard with uncertain ownership retains its diagnostic and disables deletion", async () => {
  const wire = await discardAfterReview("internal");
  await wire.sends("agents.discard_check", 2);
  await wire.refuse("agents.discard_check", "agents.unsafe_worktree");
  const dialog = screen.getByRole("dialog", { name: "작업 폴더와 브랜치 삭제 · 노트 정리" });
  expect(dialog).toHaveAccessibleDescription(/진단 discard-1/);
  expect(dialog).toHaveAccessibleDescription(/소유 상태를 확인할 수 없습니다/);
  expect(within(dialog).getByRole("button", { name: "작업 폴더와 브랜치 삭제" })).toBeDisabled();
  expect(within(dialog).getByRole("button", { name: "다시 확인" })).toBeVisible();
  expect(mutations(wire)).toEqual(["agents.discard"]);
});

test("a stale discard blocked on trust does not issue another Git query", async () => {
  const wire = await discardAfterReview("agents.project_trust_required");
  expect(await screen.findByRole("button", { name: "다시 확인" })).toBeVisible();
  expect(wire.requests("agents.discard_check")).toHaveLength(1);
  expect(mutations(wire)).toEqual(["agents.discard"]);
});

test("a reappeared worktree requires a fresh check and confirmation before ending", async () => {
  const wire = await show({ ...task("a1", "idle"), title: "노트 정리" });
  await wire.refuse("agents.rebase_status", "agents.worktree_gone");
  const old = await openEnd();
  expect(old).toHaveAccessibleDescription(/작업 폴더가 없습니다/);
  await confirm(old);
  expect((await wire.sends("agents.close")).params).toEqual({ id: "a1", stopRunning: true });
  await wire.refuse("agents.close", "agents.close_unavailable");
  expect(await within(old).findByRole("alert")).toHaveTextContent(/취소.*다시 확인/);
  expect(within(old).getByRole("button", { name: "세션 끝내기" })).toBeDisabled();
  const cancel = within(old).getByRole("button", { name: "취소" });
  expect(cancel).toHaveFocus();
  expect((await wire.sends("agents.rebase_status", 2)).params).toEqual({ id: "a1" });
  await wire.refuse("agents.rebase_status", "agents.unsafe_worktree");
  await userEvent.click(cancel);
  await userEvent.click(within(await menu()).getByRole("menuitem", { name: "폐기" }));
  await wire.sends("agents.discard_check");
  await wire.refuse("agents.discard_check", "agents.no_base_branch");
  const current = await screen.findByRole("dialog", { name: "세션 끝내기 · 노트 정리" });
  expect(current).toHaveAccessibleDescription(/Git.*폴더와 파일.*그대로/);
  expect(mutations(wire)).toEqual(["agents.close"]);
  await confirm(current);
  expect((await wire.sends("agents.close", 2)).params).toEqual({ id: "a1", stopRunning: true, missingGit: true });
  expect(mutations(wire)).toEqual(["agents.close", "agents.close"]);
});

import { hashKey } from "@tanstack/react-query";
import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider, useRpcSession } from "../../rpc/RpcProvider";
import { PaneContext } from "../../workbench/pane";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { AgentCleanup } from "./AgentCleanup";

const WORKTREE = "/fixture/owned";
const BRANCH = "agent/closed";
const IGNORED =
  "작업 폴더를 지우면 Git이 무시하는 파일도 함께 삭제됩니다. 필요한 파일은 미리 작업 폴더 밖에 보관하세요.";

/** Shows the list for one project, with `candidates` as the daemon offers them. */
async function showList(candidates: Record<string, unknown>) {
  const wire = new ProjectWire({ trustNotRequired: true });
  useCurrentProject.getState().set("owned");
  render(
    <RpcProvider client={wire.client}>
      <AgentCleanup projectId="owned" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(1));
  await act(async () => wire.reply("agents.cleanup_candidates", candidates));
  return wire;
}

/** Shows the list for one project, picks its folder and branch and opens the confirmation. */
async function confirmCleanup(candidates: Record<string, unknown> = { worktrees: [WORKTREE], branches: [BRANCH] }) {
  const wire = await showList(candidates);
  await userEvent.click(await screen.findByRole("checkbox", { name: WORKTREE }));
  await userEvent.click(screen.getByRole("checkbox", { name: BRANCH }));
  await userEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(2));
  await act(async () => wire.reply("agents.cleanup_candidates", candidates));
  const dialog = await screen.findByRole("dialog", { name: "선택 항목 정리" });
  return { wire, dialog };
}

/** Confirms, and the daemon refuses the cleanup with `error`. */
async function refuse(error: { code: string; detail?: unknown }, diagnosticId?: string) {
  const { wire, dialog } = await confirmCleanup();
  await userEvent.click(within(dialog).getByRole("button", { name: "정리" }));
  await waitFor(() => expect(wire.requests("agents.cleanup")).toHaveLength(1));
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.cleanup").id, error, diagnosticId }));
  return within(dialog).findByRole("alert");
}

test("the work folder selection warns that ignored files will also be deleted", async () => {
  await showList({ worktrees: [WORKTREE], branches: [BRANCH] });
  await screen.findByRole("checkbox", { name: WORKTREE });
  expect(screen.getByRole("group", { name: "작업 폴더" })).toHaveAccessibleDescription(IGNORED);
  expect(screen.queryByText(/안전한 항목/)).not.toBeInTheDocument();
});

test("the accessible deletion confirmation repeats the ignored file warning", async () => {
  const { dialog } = await confirmCleanup();
  expect(dialog).toHaveAccessibleDescription(`현재 프로젝트의 작업 폴더 1개와 브랜치 1개를 삭제합니다. ${IGNORED}`);
});

test("a cleanup that preserves edits names the files and recommends saving them outside the work folder", async () => {
  const alert = await refuse({ code: "agents.worktree_dirty", detail: { files: ["notes.txt", "build/out.bin"] } });
  expect(alert).toHaveTextContent(
    "작업 폴더에 변경이 있어 폴더와 브랜치를 남겼습니다. Git이 무시하는 파일도 확인하고 필요한 변경을 작업 폴더 밖에 보관하세요. 정리 명령이 파일을 남기면 명령을 수정하세요. 폴더를 작업 종료 시점의 상태로 맞춘 뒤 다시 정리하세요.",
  );
  expect(alert).toHaveTextContent("변경 파일: notes.txt, build/out.bin");
  expect(alert).not.toHaveTextContent("커밋한 뒤");
  // This line is in the list already.
  expect(alert).not.toHaveTextContent("정리 후보에서");
});

test("cleanup asks about ignored files if Git could not name the changes", async () => {
  const alert = await refuse({ code: "agents.worktree_dirty", detail: { files: [] } });
  expect(alert).toHaveTextContent("작업 폴더가 그대로인지 확인할 수 없어 폴더와 브랜치를 남겼습니다.");
  expect(alert).toHaveTextContent("Git이 무시하는 파일도 확인하고 필요한 변경을 작업 폴더 밖에 보관하세요.");
  expect(alert).not.toHaveTextContent("변경 파일:");
});

test("a cleanup refused for an unfinished merge or rebase says to abort it in the work folder, not finish it", async () => {
  const alert = await refuse({ code: "agents.operation_in_progress" });
  // Finishing it commits, which moves the folder off the head the task closed with.
  expect(alert).toHaveTextContent(
    "작업 폴더에 끝나지 않은 Git 작업(병합·cherry-pick 등)이 있습니다. 작업 폴더에서 그 작업을 마치지 말고 중단한 뒤(예: git merge --abort, git cherry-pick --abort) 다시 정리하세요. 마치면 커밋이 생겨 이 작업 폴더는 다시 정리 후보에 나오지 않습니다.",
  );
  expect(alert).not.toHaveTextContent("다른 Git 작업");
  expect(alert).not.toHaveTextContent("정리 후보에서");
});

test("a cleanup stopped by a failed teardown identifies the command and explains how to get listed again", async () => {
  const alert = await refuse({ code: "agents.teardown_failed", detail: { index: 2, exit_code: 3 } }, "diag-7");
  expect(alert).toHaveTextContent(
    "정리 명령이 실패했습니다(종료 코드 3). 필요한 변경을 작업 폴더 밖에 보관하세요. 프로젝트 설정 파일 .devbox/devbox.toml의 [agent] teardown 2번째 명령을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 정리 후보에 다시 표시됩니다. · 진단 diag-7",
  );
  expect(alert).not.toHaveTextContent("정리 후보에서");
});

const SUBMODULES = `하위 모듈이 있는 작업 폴더는 devbox가 지우지 않습니다. ${IGNORED} 하위 모듈의 변경은 커밋하고 커밋은 push한 뒤 프로젝트 폴더의 터미널에서 git worktree remove --force '${WORKTREE}'로 직접 지우세요.`;

test("a work folder with submodules is listed apart with how to remove it, and cannot be selected", async () => {
  await showList({ worktrees: [], branches: [], submodules: [WORKTREE] });
  const kept = await screen.findByRole("region", { name: "직접 지울 작업 폴더" });
  expect(kept).toHaveTextContent(`${WORKTREE} ${SUBMODULES}`);
  // Git removes it only with force, which devbox never uses: it is not selectable.
  expect(within(kept).queryByRole("checkbox")).not.toBeInTheDocument();
  expect(screen.queryByRole("checkbox", { name: WORKTREE })).not.toBeInTheDocument();
  expect(screen.getByText("정리할 항목이 없습니다")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "선택 항목 정리" })).toBeDisabled();
});

test("a cleanup refused for submodules gives the command that removes the folder", async () => {
  const alert = await refuse({ code: "agents.worktree_has_submodules", detail: { path: WORKTREE } });
  expect(alert).toHaveTextContent(SUBMODULES);
});

const USED = {
  path: "/fixture/used",
  users: [
    { kind: "agent", id: "a1", name: "로그인 고치기" },
    { kind: "terminal", id: "t1", name: "zsh" },
  ],
  total: 2,
};

test("a used folder is listed apart with who uses it, and cannot be selected", async () => {
  await showList({ worktrees: [], branches: [], inUse: [USED] });
  const used = await screen.findByRole("region", { name: "사용 중인 폴더" });
  expect(used).toHaveTextContent(
    '/fixture/used 다른 곳에서 쓰고 있어 작업 폴더를 지우지 않았습니다. 작업 "로그인 고치기", 터미널 "zsh"을(를) 끝내거나 다른 폴더로 옮긴 뒤 다시 정리하세요.',
  );
  expect(used).not.toHaveTextContent("정리 후보에서");
  expect(within(used).queryByRole("checkbox")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "선택 항목 정리" })).toBeDisabled();
});

test("a used folder can be selected once a refresh finds it free", async () => {
  const wire = await showList({ worktrees: [], branches: [], inUse: [USED] });
  await screen.findByRole("region", { name: "사용 중인 폴더" });
  await userEvent.click(screen.getByRole("button", { name: "정리 목록 새로고침" }));
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(2));
  await act(async () => wire.reply("agents.cleanup_candidates", { worktrees: [USED.path], branches: [] }));
  await userEvent.click(await screen.findByRole("checkbox", { name: USED.path }));
  expect(screen.queryByRole("region", { name: "사용 중인 폴더" })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "선택 항목 정리" })).toBeEnabled();
});

test("returning to the list reads it again, since a shell that left sends no event", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  useCurrentProject.getState().set("owned");
  const view = (shown: boolean) => (
    <RpcProvider client={wire.client}>{shown && <AgentCleanup projectId="owned" />}</RpcProvider>
  );
  const { rerender } = render(view(true));
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(1));
  await act(async () => wire.reply("agents.cleanup_candidates", { worktrees: [], branches: [], inUse: [USED] }));
  await screen.findByRole("region", { name: "사용 중인 폴더" });
  rerender(view(false));
  rerender(view(true));
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(2));
});

test("a cleanup refused for a used folder names who uses it and says to clean up again", async () => {
  const alert = await refuse({ code: "agents.folder_in_use", detail: { users: USED.users, total: 2 } });
  expect(alert).toHaveTextContent('터미널 "zsh"을(를) 끝내거나 다른 폴더로 옮긴 뒤 다시 정리하세요.');
  expect(alert).not.toHaveTextContent("다시 시도하세요");
});

const OFF_BASE = "스쿼시·PR로 닫힘 — 브랜치의 개별 커밋은 기준 브랜치에 없습니다";
const MIXED = {
  worktrees: [WORKTREE, "/fixture/merged"],
  branches: [BRANCH, "agent/merged"],
  offBase: [WORKTREE, BRANCH],
};

test("the folder and branch of a task closed by squash or PR say the branch's own commits are not on the base branch", async () => {
  await showList(MIXED);
  // Only the items the daemon marks; the ones merged as usual have no such note.
  expect(await screen.findByRole("checkbox", { name: WORKTREE })).toHaveAccessibleDescription(OFF_BASE);
  expect(screen.getByRole("checkbox", { name: BRANCH })).toHaveAccessibleDescription(OFF_BASE);
  expect(screen.getByRole("checkbox", { name: "/fixture/merged" })).not.toHaveAccessibleDescription();
  expect(screen.getByRole("checkbox", { name: "agent/merged" })).not.toHaveAccessibleDescription();
});

test("the confirmation repeats that note for each such item it is about to delete", async () => {
  const { dialog } = await confirmCleanup(MIXED);
  expect(within(dialog).getAllByText(OFF_BASE)).toHaveLength(2);
});

const CANDIDATES = "agents.cleanup_candidates";
const BRANCH_ONLY = { worktrees: [], branches: [BRANCH] };

test.each(["custom", "collision"])(
  "cleanup checks the exact candidate key without scanning the cache (%s)",
  async (mode) => {
    const wire = new ProjectWire();
    useCurrentProject.getState().set("owned");
    let show = false;
    const { result, rerender } = renderHook(useRpcSession, {
      wrapper: ({ children }) => (
        <RpcProvider client={wire.client}>
          {children}
          {show && <AgentCleanup projectId="owned" />}
        </RpcProvider>
      ),
    });
    await waitFor(() => expect(result.current.state).toBe("ready"));
    const { qc } = result.current;
    qc.setQueryDefaults([CANDIDATES], {
      queryKeyHashFn: (key) => (mode === "collision" ? "same" : `custom-${hashKey(key)}`),
    });
    qc.setQueryData([CANDIDATES, { projectId: "other" }], BRANCH_ONLY);
    if (mode === "custom") qc.setQueryData([CANDIDATES, { projectId: "owned" }], BRANCH_ONLY);
    show = true;
    rerender();
    // The list is read on mount even with a kept answer; a press waits for that read.
    await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(1));
    await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
    await userEvent.click(await screen.findByRole("checkbox", { name: BRANCH }));
    const scan = vi.spyOn(qc.getQueryCache(), "getAll");
    await userEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
    expect(wire.requests(CANDIDATES)).toHaveLength(mode === "custom" ? 2 : 1);
    if (mode === "custom") {
      await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
      expect(await screen.findByRole("dialog")).toHaveTextContent(BRANCH);
    } else expect(screen.queryByRole("dialog")).toBeNull();
    expect(scan).not.toHaveBeenCalled();
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
  },
);

function refresh(wire: ProjectWire, type: "event" | "resync" = "event") {
  const subId = wire.sent.find((message) => message.topic === "agents.changed")?.id;
  wire.deliver(type === "event" ? { type, subId, rev: "2", payload: { rev: "2", id: "closed" } } : { type, subId });
}

async function startBranchRecheck() {
  const wire = await showList(BRANCH_ONLY);
  await userEvent.click(await screen.findByRole("checkbox", { name: BRANCH }));
  await userEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
  expect(wire.requests(CANDIDATES)).toHaveLength(2);
  return wire;
}

test.each(["event", "resync"] as const)(
  "a cancelled cleanup recheck cannot use cached candidates after %s",
  async (type) => {
    const wire = await startBranchRecheck();
    const id = wire.request(CANDIDATES, -1).id;
    await act(async () => refresh(wire, type));
    expect(wire.sent).toContainEqual({ type: "cancel", id });
    expect(wire.requests(CANDIDATES)).toHaveLength(3);
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => {
      wire.deliver({ type: "response", id, result: BRANCH_ONLY });
      wire.reply(CANDIDATES, { worktrees: [], branches: [] });
    });
    await screen.findByText("정리할 항목이 없습니다");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
  },
);

test.each(["event", "resync"] as const)(
  "cleanup rejects a click immediately after %s, before refetch",
  async (type) => {
    const { wire, dialog } = await confirmCleanup();
    const confirm = within(dialog).getByRole("button", { name: "정리" });
    await act(async () => {
      refresh(wire, type);
      expect(wire.requests(CANDIDATES)).toHaveLength(2);
      expect(confirm).toBeEnabled();
      fireEvent.click(confirm);
    });
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
    expect(wire.requests(CANDIDATES)).toHaveLength(3);
    await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
    expect(await within(dialog).findByRole("button", { name: "다시 확인" })).toBeEnabled();
    expect(confirm).toBeDisabled();
  },
);

function nextSend(wire: ProjectWire) {
  const send = wire.send.bind(wire);
  return new Promise<void>((resolve) => {
    vi.spyOn(wire, "send").mockImplementationOnce((frame) => {
      send(frame);
      resolve();
    });
  });
}

test("a settling cleanup response cannot clear a newer invalidation before the next refresh", async () => {
  const { wire, dialog } = await confirmCleanup();
  const confirm = within(dialog).getByRole("button", { name: "정리" });
  const sent = nextSend(wire);
  await act(async () => {
    refresh(wire);
    await sent;
    wire.reply(CANDIDATES, { worktrees: [WORKTREE], branches: [BRANCH] });
    // Deliver resync after the response settles but before Query commits the same list.
    await Promise.resolve();
    refresh(wire, "resync");
    await Promise.resolve();
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);
  });
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
  expect(wire.requests(CANDIDATES)).toHaveLength(4);
});

test("cleanup checks the live query on clicks before the pending refresh reaches the dialog", async () => {
  const { wire, dialog } = await confirmCleanup();
  const confirm = within(dialog).getByRole("button", { name: "정리" });
  const sent = nextSend(wire);
  await act(async () => {
    refresh(wire);
    await sent;
    expect(wire.requests(CANDIDATES)).toHaveLength(3);
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);
  });
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
  await waitFor(() => expect(confirm).toBeDisabled());
  await act(async () => wire.reply(CANDIDATES, { worktrees: [WORKTREE], branches: [BRANCH] }));
  await waitFor(() => expect(confirm).toBeEnabled());
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
});

test.each(["worktree", "branch", "warning", "error"] as const)(
  "cleanup requires another check after the displayed candidates change (%s)",
  async (cause) => {
    const { wire, dialog } = await confirmCleanup();
    const confirm = within(dialog).getByRole("button", { name: "정리" });
    await act(async () => refresh(wire, "resync"));
    expect(wire.requests(CANDIDATES)).toHaveLength(3);
    await act(async () => {
      if (cause === "error") wire.fail(CANDIDATES);
      else if (cause === "warning")
        wire.reply(CANDIDATES, { worktrees: [WORKTREE], branches: [BRANCH], offBase: [BRANCH] });
      else wire.reply(CANDIDATES, cause === "worktree" ? BRANCH_ONLY : { worktrees: [WORKTREE], branches: [] });
    });
    await waitFor(() => expect(confirm).toBeDisabled());
    fireEvent.click(confirm);
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
    await userEvent.click(await within(dialog).findByRole("button", { name: "다시 확인" }));
    await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(4));
    expect(wire.requests("projects.trust_preview")).toHaveLength(2);
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => wire.reply(CANDIDATES, { worktrees: [WORKTREE], branches: [BRANCH] }));
    const fresh = await screen.findByRole("dialog");
    expect(within(fresh).getByRole("button", { name: "정리" })).toBeEnabled();
    expect(within(fresh).getByRole("button", { name: "취소" })).toHaveFocus();
    await userEvent.click(within(fresh).getByRole("button", { name: "취소" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
  },
);

test("cleanup can retry a cancelled recheck after reconnect without accepting the late response", async () => {
  const wire = await startBranchRecheck();
  const id = wire.request(CANDIDATES, -1).id;
  await act(async () => wire.close());
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(3));
  await act(async () => {
    wire.deliver({ type: "response", id, result: BRANCH_ONLY });
    wire.reply(CANDIDATES, BRANCH_ONLY);
  });
  const open = screen.getByRole("button", { name: "선택 항목 정리" });
  await waitFor(() => expect(open).toBeEnabled());
  expect(screen.queryByRole("dialog")).toBeNull();
  await userEvent.click(open);
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(4));
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
  expect(await screen.findByRole("dialog")).toHaveTextContent(BRANCH);
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
});

test("cleanup cannot turn a cancelled recheck into a confirmation after the project changes", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  const page = (projectId: string) => (
    <RpcProvider client={wire.client}>
      <AgentCleanup key={projectId} projectId={projectId} />
    </RpcProvider>
  );
  useCurrentProject.getState().set("owned");
  const view = render(page("owned"));
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(1));
  await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
  await userEvent.click(await screen.findByRole("checkbox", { name: BRANCH }));
  await userEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
  const id = wire.request(CANDIDATES, 1).id;
  useCurrentProject.getState().set("second");
  view.rerender(page("second"));
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(3));
  expect(wire.request(CANDIDATES, -1).params).toEqual({ projectId: "second" });
  await act(async () => {
    wire.deliver({ type: "response", id, result: BRANCH_ONLY });
    wire.reply(CANDIDATES, BRANCH_ONLY);
  });
  expect(await screen.findByRole("checkbox", { name: BRANCH })).not.toBeChecked();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
});

test("a cache write cannot pass for a cancelled cleanup read", async () => {
  const wire = new ProjectWire();
  useCurrentProject.getState().set("owned");
  const { result } = renderHook(useRpcSession, {
    wrapper: ({ children }) => (
      <RpcProvider client={wire.client}>
        {children}
        <AgentCleanup projectId="owned" />
      </RpcProvider>
    ),
  });
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(1));
  await act(async () => wire.reply(CANDIDATES, BRANCH_ONLY));
  await userEvent.click(await screen.findByRole("checkbox", { name: BRANCH }));
  await userEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
  const id = wire.request(CANDIDATES, 1).id;
  const queryKey = [CANDIDATES, { projectId: "owned" }];
  await act(async () => {
    result.current.qc.setQueryData(queryKey, BRANCH_ONLY);
    await result.current.qc.cancelQueries({ queryKey });
    wire.deliver({ type: "response", id, error: { code: "internal" } });
  });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: "선택 항목 정리" })).toBeEnabled();
  expect(wire.requests("agents.cleanup")).toHaveLength(0);
});

test("cleanup rechecks after a lost reply and retries the same intent against the same daemon", async () => {
  const { wire, dialog } = await confirmCleanup();
  await userEvent.click(within(dialog).getByRole("button", { name: "정리" }));
  await waitFor(() => expect(wire.requests("agents.cleanup")).toHaveLength(1));
  const first = wire.request("agents.cleanup");
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(3));
  const list = { worktrees: [WORKTREE], branches: [BRANCH] };
  await act(async () => wire.reply(CANDIDATES, list));
  await userEvent.click(await within(dialog).findByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(wire.requests(CANDIDATES)).toHaveLength(4));
  await act(async () => wire.reply(CANDIDATES, list));
  const fresh = await screen.findByRole("dialog");
  expect(wire.requests("agents.cleanup")).toHaveLength(1);
  await userEvent.click(within(fresh).getByRole("button", { name: "정리" }));
  await waitFor(() => expect(wire.requests("agents.cleanup")).toHaveLength(2));
  expect(wire.request("agents.cleanup", 1).clientRequestId).toBe(first.clientRequestId);
});

test("a list that could not be read says why in words, not by its code", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentCleanup projectId="a" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.cleanup_candidates").id,
      error: { code: "agents.folder_use_unknown" },
    }),
  );
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("작업 폴더를 쓰는 곳이 있는지 확인하지 못해 지우지 않았습니다.");
  expect(alert).not.toHaveTextContent("agents.folder_use_unknown");
});

test("what was ticked leaves with its tab and is stored nowhere", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  useCurrentProject.getState().set("owned");
  const pane = { id: 9101, key: "page:settings", active: true, holdsFocus: () => true };
  const page = (shown: boolean) => (
    <RpcProvider client={wire.client}>
      {shown && (
        <PaneContext.Provider value={pane}>
          <AgentCleanup projectId="owned" />
        </PaneContext.Provider>
      )}
    </RpcProvider>
  );
  const view = render(page(true));
  await waitFor(() => expect(wire.requests("agents.cleanup_candidates")).toHaveLength(1));
  await act(async () => wire.reply("agents.cleanup_candidates", { worktrees: [WORKTREE], branches: [BRANCH] }));
  const box = () => screen.findByRole("checkbox", { name: WORKTREE });
  await userEvent.click(await box());
  expect(await box()).toBeChecked();
  view.rerender(page(false));
  view.rerender(page(true));
  expect(await box()).not.toBeChecked();
  const stored = Object.keys(localStorage).map((key) => localStorage.getItem(key));
  expect(stored.join()).not.toContain(WORKTREE);
});

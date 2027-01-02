import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { METHOD_INFO } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useCurrentProject } from "../../projects/store";
import { ProjectWire } from "../../projects/test-wire";
import { registerSettingsNavigation, useSettingsUi } from "../../settings/open";
import { chatTask, task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { AgentHeader } from "./AgentHeader";

test("only an owned chat in the main window offers a scoped follow-up", async () => {
  const wire = new ProjectWire();
  const header = (item: ReturnType<typeof task>, popout = false) => (
    <RpcProvider client={wire.client}>
      <AgentHeader task={item} place="fixture" toolName="Codex" popout={popout} />
    </RpcProvider>
  );
  const chat = chatTask("a");
  const view = render(header(chat));
  expect(await screen.findByRole("button", { name: "자동 실행" })).toBeVisible();
  for (const hidden of [header(chat, true), header({ ...chat, delegatedBy: "parent" }), header(task("a"))]) {
    view.rerender(hidden);
    expect(screen.queryByRole("button", { name: "자동 실행" })).toBeNull();
  }
});

test.each(["running", "idle", "closed"] as const)(
  "[같은 지시로 새 작업] on a %s task opens the new task form with only its first prompt, place and project",
  async (state) => {
    useAgentsUi.getState().setCreating(false);
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <AgentHeader
          task={{
            ...task("a", state, 1000),
            projectId: "b",
            prompt: "원래 지시",
            followUps: [{ atMs: 2000, text: "이어서 보낸 지시", delivery: "delivered" }],
          }}
          place="family"
          toolName="Codex"
        />
      </RpcProvider>,
    );
    try {
      await userEvent.click(screen.getByRole("button", { name: "같은 지시로 새 작업" }));
      // Title and base branch keep the form's own defaults; nothing is started from here.
      expect(useAgentsUi.getState()).toMatchObject({
        creating: true,
        draft: { prompt: "원래 지시", kind: "worktree", projectId: "b" },
      });
      expect(Object.keys(useAgentsUi.getState().draft ?? {}).sort()).toEqual(["kind", "mode", "projectId", "prompt"]);
      expect(
        wire.sent.filter(
          (message) =>
            typeof message.method === "string" &&
            METHOD_INFO[message.method as keyof typeof METHOD_INFO]?.kind === "mutation",
        ),
      ).toEqual([]);
    } finally {
      useAgentsUi.getState().setCreating(false);
    }
  },
);

// A real project start stores its base branch too: only the reason tells a failed preparation apart.
test.each([
  ["project start", "project", "main", null, { kind: "project" }],
  ["project task whose tool failed", "project", "main", "exit:1", { kind: "project" }],
  ["work folder that could not be made", "project", "main", "branch_exists", { kind: "worktree" }],
  ["chosen folder", "directory", null, null, { kind: "directory", path: "/srv/app" }],
  ["new folder", "managed", null, null, { kind: "managed" }],
] as const)("[같은 지시로 새 작업] after a %s proposes that place", async (_, location, baseBranch, reason, place) => {
  useAgentsUi.getState().setCreating(false);
  render(
    <RpcProvider client={new ProjectWire().client}>
      <AgentHeader
        task={{ ...task("a"), location, baseBranch, reason, projectId: null, workdir: "/srv/app", prompt: "p" }}
        place="~"
        toolName="Codex"
      />
    </RpcProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "같은 지시로 새 작업" }));
  expect(useAgentsUi.getState().draft).toEqual({ prompt: "p", projectId: null, mode: "cli", ...place });
  useAgentsUi.getState().setCreating(false);
});

test("header shows raw overlapping token counters, fixed closed age and cleanup diagnostics", async () => {
  const wire = new ProjectWire();
  const item = {
    ...task("a", "closed", 1000),
    closedMs: 2000,
    closedHow: "merged" as const,
    cleanupError: JSON.stringify({ code: "agents.unsafe_worktree" }),
  };
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader task={item} place="fixture" toolName="Codex" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.usage")).toHaveLength(1));
  expect(screen.queryByText("토큰 알 수 없음")).not.toBeInTheDocument();
  await act(async () =>
    wire.reply("agents.usage", { tokens: { input: 10, output: 2, cacheRead: 8, cacheWrite: 3 }, truncated: true }),
  );
  expect(await screen.findByText("입력 10")).toBeInTheDocument();
  expect(screen.getByText("출력 2")).toBeInTheDocument();
  expect(screen.getByText("캐시 읽기 8")).toBeInTheDocument();
  expect(screen.getByText("캐시 쓰기 3")).toBeInTheDocument();
  expect(screen.getByText("토큰 기록 일부")).toBeInTheDocument();
  expect(screen.getByText("경과 1초")).toBeInTheDocument();
  expect(screen.queryByText("CPU 알 수 없음")).not.toBeInTheDocument();
  expect(screen.queryByText("메모리 알 수 없음")).not.toBeInTheDocument();
  expect(screen.getByRole("alert")).toHaveTextContent("작업 폴더의 소유 상태를 확인할 수 없습니다.");
});

function header(cleanupError: string) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader
        task={{ ...task("a", "closed", 1000), closedHow: "merged", cleanupError }}
        place="fixture"
        toolName="Codex"
      />
    </RpcProvider>,
  );
}

test("cleanup_error_shows_cause_and_next_action", async () => {
  const raw = JSON.stringify({ code: "agents.worktree_dirty", detail: { files: ["retained.txt"] } });
  header(raw);
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent("정리하지 못한 항목이 있습니다.");
  expect(alert).toHaveTextContent(
    "작업 폴더에 변경이 있어 폴더와 브랜치를 남겼습니다. Git이 무시하는 파일도 확인하고 필요한 변경을 작업 폴더 밖에 보관하세요. 정리 명령이 파일을 남기면 명령을 수정하세요. 폴더를 작업 종료 시점의 상태로 맞춘 뒤 설정 → 에이전트 → 정리 후보에서 다시 정리하세요.",
  );
  expect(alert).not.toHaveTextContent("커밋한 뒤");
  expect(alert).not.toHaveTextContent("다시 시도");
  // The stored text, with the files it names, is only the details behind [자세히].
  expect(screen.queryByText(raw)).not.toBeInTheDocument();
  expect(document.body).not.toHaveTextContent("agents.worktree_dirty");
  expect(document.body).not.toHaveTextContent("retained.txt");
  const details = screen.getByRole("button", { name: "자세히" });
  expect(details).toHaveAttribute("aria-expanded", "false");
  await userEvent.click(details);
  expect(details).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByText(raw)).toBeInTheDocument();
  expect(screen.getByText(raw)).toHaveTextContent("retained.txt");
  await userEvent.click(details);
  expect(screen.queryByText(raw)).not.toBeInTheDocument();
});

test("cleanup explains how to inspect index flags before retrying", async () => {
  await act(async () => header(JSON.stringify({ code: "agents.worktree_changes_hidden" })));
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent("git ls-files -v");
  expect(alert).toHaveTextContent("assume-unchanged");
  expect(alert).toHaveTextContent("skip-worktree");
  expect(alert).toHaveTextContent("정리 후보");
});

test("a failed teardown's notice explains how to fix the command and get the work folder listed again", async () => {
  const raw = JSON.stringify({ code: "agents.teardown_failed", detail: { index: 2, exit_code: 3 } });
  await act(async () => header(raw));
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent("정리하지 못한 항목이 있습니다. 정리 명령이 실패했습니다(종료 코드 3).");
  expect(alert).toHaveTextContent("필요한 변경을 작업 폴더 밖에 보관하세요.");
  // The notice is outside settings, so it names the whole way to the list.
  expect(alert).toHaveTextContent(
    "프로젝트 설정 파일 .devbox/devbox.toml의 [agent] teardown 2번째 명령을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 설정 → 에이전트 → 정리 후보에 다시 표시됩니다.",
  );
  expect(alert).not.toHaveTextContent("원인을 확인하지 못했습니다.");
  expect(alert).not.toHaveTextContent("남은 항목을 확인하세요");
});

test("a teardown stopped without an exit code says it hit the time limit or was killed", async () => {
  await act(async () =>
    header(JSON.stringify({ code: "agents.teardown_failed", detail: { index: 1, exit_code: null } })),
  );
  expect(screen.getByRole("alert")).toHaveTextContent(
    "정리하지 못한 항목이 있습니다. 정리 명령이 60초 제한 시간을 넘겨 중단됐거나 강제로 종료됐습니다.",
  );
});

test("a work folder kept for its submodules: the notice gives the command that removes it, then points to the cleanup list", async () => {
  await act(async () =>
    header(JSON.stringify({ code: "agents.worktree_has_submodules", detail: { path: "/fixture/owned" } })),
  );
  expect(screen.getByRole("alert")).toHaveTextContent(
    "정리하지 못한 항목이 있습니다. 하위 모듈이 있는 작업 폴더는 devbox가 지우지 않습니다. 작업 폴더를 지우면 Git이 무시하는 파일도 함께 삭제됩니다. 필요한 파일은 미리 작업 폴더 밖에 보관하세요. 하위 모듈의 변경은 커밋하고 커밋은 push한 뒤 프로젝트 폴더의 터미널에서 git worktree remove --force '/fixture/owned'로 직접 지우세요. 설정 → 에이전트 → 정리 후보에서 남은 항목을 확인하세요.",
  );
});

test("a work folder kept for an unfinished merge or rebase: the notice says to abort it, not finish it, then points to the cleanup list", async () => {
  await act(async () => header(JSON.stringify({ code: "agents.operation_in_progress" })));
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent(
    "정리하지 못한 항목이 있습니다. 작업 폴더에 끝나지 않은 Git 작업(병합·cherry-pick 등)이 있습니다. 작업 폴더에서 그 작업을 마치지 말고 중단한 뒤(예: git merge --abort, git cherry-pick --abort) 설정 → 에이전트 → 정리 후보에서 다시 정리하세요. 마치면 커밋이 생겨 이 작업 폴더는 다시 정리 후보에 나오지 않습니다.",
  );
  // The table's copy, for a rebase or merge, says to finish the operation, which would commit.
  expect(alert).not.toHaveTextContent("다른 Git 작업");
  expect(alert).not.toHaveTextContent("진행 중인 작업을 마친 뒤");
});

test("a merge's own next action never reaches the notice: other codes point to the cleanup list, and the stored text stays under [자세히]", async () => {
  const raw = JSON.stringify({ code: "agents.base_dirty", detail: { files: ["a.txt", "b.txt"] } });
  header(raw);
  const alert = screen.getByRole("alert");
  expect(alert).toHaveTextContent("기준 체크아웃에 커밋하지 않은 변경이 있어 병합하지 않았습니다.");
  expect(alert).toHaveTextContent("설정 → 에이전트 → 정리 후보에서 남은 항목을 확인하세요.");
  // That action was written for the merge; a closed task has no merge to try again.
  expect(alert).not.toHaveTextContent("다시 시도");
  expect(alert).not.toHaveTextContent("a.txt");
  expect(screen.queryByText(raw)).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "자세히" }));
  expect(screen.getByText(raw)).toHaveTextContent("a.txt");
});

test.each([
  ["fixture branch retained"],
  ["정리 중 오류가 발생했습니다. 작업 폴더와 브랜치를 확인해 주세요"],
  ["agents.cleanup_failed"],
  ['{"code":"agents.cleanup_failed"}'],
  ['{"code":"agents.does_not_exist","detail":{}}'],
  ['{"code":"constructor"}'],
  ['{"detail":{"files":["x"]}}'],
  ['{"code":7}'],
  ['"agents.worktree_dirty"'],
  ["null"],
  ["{not json"],
])(
  "a cleanup error without a known code gets the general cause and action, and its text stays hidden (%s)",
  async (raw) => {
    header(raw);
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("정리하지 못한 항목이 있습니다.");
    expect(alert).toHaveTextContent("원인을 확인하지 못했습니다.");
    expect(alert).toHaveTextContent("설정 → 에이전트 → 정리 후보에서 남은 항목을 확인하세요.");
    expect(document.body).not.toHaveTextContent(raw);
    await userEvent.click(screen.getByRole("button", { name: "자세히" }));
    expect(screen.getByText(raw)).toBeInTheDocument();
  },
);

test("no cleanup notice is shown when nothing was left behind", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader task={task("a", "closed", 1000)} place="fixture" toolName="Codex" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.queryByText(/정리하지 못한 항목/)).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "자세히" })).not.toBeInTheDocument();
});

test("cleanup notice links directly to agents settings for the task project except in popouts", async () => {
  const nav = vi.fn();
  const unreg = registerSettingsNavigation(nav);
  useCurrentProject.setState({ id: undefined });
  useSettingsUi.setState({ tab: "general" });
  try {
    const wire = new ProjectWire();
    const item = {
      ...task("a", "closed", 1000),
      projectId: "proj-42",
      closedHow: "merged" as const,
      cleanupError: JSON.stringify({ code: "agents.worktree_dirty" }),
    };
    const { rerender } = render(
      <RpcProvider client={wire.client}>
        <AgentHeader task={item} place="fixture" toolName="Codex" />
      </RpcProvider>,
    );
    await userEvent.click(screen.getByRole("button", { name: "정리 후보 보기" }));
    expect(useCurrentProject.getState().id).toBe("proj-42");
    expect(useSettingsUi.getState().tab).toBe("agents");
    expect(nav).toHaveBeenCalledOnce();
    rerender(
      <RpcProvider client={wire.client}>
        <AgentHeader task={item} place="fixture" toolName="Codex" popout />
      </RpcProvider>,
    );
    expect(screen.queryByRole("button", { name: "정리 후보 보기" })).toBeNull();
  } finally {
    unreg();
  }
});

describe("the time in the head", () => {
  beforeEach(() => void vi.useFakeTimers({ now: 1_000_000 }));
  afterEach(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
    // First: the spies stand on the clocks of the fake timers.
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
  const show = (state: Parameters<typeof task>[1], createdMs: number) => {
    const wire = new ProjectWire();
    const node = (state: Parameters<typeof task>[1]) => (
      <RpcProvider client={wire.client}>
        <AgentHeader task={task("a", state, createdMs)} place="fixture" toolName="Codex" behind={0} />
      </RpcProvider>
    );
    const view = render(node(state));
    return { become: (next: Parameters<typeof task>[1]) => view.rerender(node(next)) };
  };
  const time = () => screen.getByText(/^경과/).textContent;
  const pass = (ms: number) => act(async () => vi.advanceTimersByTime(ms));
  const see = (value: "visible" | "hidden") =>
    act(async () => {
      Object.defineProperty(document, "visibilityState", { configurable: true, value });
      document.dispatchEvent(new Event("visibilitychange"));
    });
  test("uses days and hours for long tasks", async () => {
    await act(async () => show("idle", 1_000_000 - 26 * 3600_000));
    expect(time()).toBe("경과 1일 2시간");
    expect(screen.queryByText("뒤처짐 0")).not.toBeInTheDocument();
  });

  test.each(["preparing", "running"] as const)("goes on while the task is %s", async (state) => {
    show(state, 1_000_000);
    expect(time()).toBe("경과 0초");
    await pass(7000);
    expect(time()).toBe("경과 7초");
    await pass(60_000);
    expect(time()).toBe("경과 1분");
  });

  /** Tells how many clocks run of those that were started since. */
  const counted = () => {
    const set = vi.spyOn(window, "setInterval");
    const clear = vi.spyOn(window, "clearInterval");
    return () => {
      const cleared = clear.mock.calls.map(([clock]) => clock as unknown);
      return set.mock.results.filter(({ value }) => !cleared.includes(value)).length;
    };
  };
  const watchSize = () => {
    const observe = vi.fn();
    let notify: ResizeObserverCallback | undefined;
    const disconnect = vi.fn(() => {
      notify = undefined;
    });
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: ResizeObserverCallback) {
          notify = callback;
        }
        observe = observe;
        disconnect = disconnect;
      },
    );
    const resize = (height: number, box: "content" | "border" = "content") => {
      const entry = box === "border" ? { borderBoxSize: [{ blockSize: height }] } : { contentRect: { height } };
      act(() => notify?.([entry as unknown as ResizeObserverEntry], {} as ResizeObserver));
    };
    return { observe, disconnect, resize };
  };

  test("a folded head can start with no size notification and shows the elapsed time at once", async () => {
    const { resize } = watchSize();
    const clocks = counted();
    show("running", 999_000);
    expect(time()).toBe("경과 1초");
    expect(clocks()).toBe(0);
    await pass(2000);
    resize(16);
    expect(time()).toBe("경과 3초");
    expect(clocks()).toBe(1);
    resize(0);
    expect(clocks()).toBe(0);
    await pass(4000);
    resize(16);
    expect(time()).toBe("경과 7초");
    expect(clocks()).toBe(1);
  });

  test("unfolding an idle head by CSS alone refreshes the elapsed time without starting a clock", async () => {
    const { resize } = watchSize();
    const clocks = counted();
    show("idle", 999_000);
    // Let the initial usage query settle before the pane folds.
    await pass(0);
    resize(16);
    resize(0);
    await pass(3000);
    expect(time()).toBe("경과 1초");
    // No new task data or click on the disclosure.
    resize(16);
    expect(time()).toBe("경과 4초");
    await pass(2000);
    expect(time()).toBe("경과 4초");
    expect(clocks()).toBe(0);
  });

  test("a fixed closing time needs neither a size observer nor a clock", async () => {
    const { observe } = watchSize();
    const clocks = counted();
    await act(async () => show("closed", 999_000));
    expect(observe).not.toHaveBeenCalled();
    expect(clocks()).toBe(0);
  });

  test("a task restarted while folded waits for a visible size", async () => {
    const { observe, resize } = watchSize();
    const clocks = counted();
    const chat = await act(async () => show("idle", 1_000_000));
    chat.become("preparing");
    expect(observe).toHaveBeenCalledWith(screen.getByText(/^경과/));
    resize(16);
    expect(clocks()).toBe(1);
    chat.become("idle");
    expect(clocks()).toBe(0);
    resize(0);
    chat.become("running");
    expect(clocks()).toBe(0);
    resize(16);
    expect(clocks()).toBe(1);
  });

  test("a head first sized in a hidden window keeps one clock from preparing to running", async () => {
    const { observe, disconnect, resize } = watchSize();
    const clocks = counted();
    await see("hidden");
    const chat = show("preparing", 1_000_000);
    resize(16, "border");
    expect(clocks()).toBe(0);
    await pass(5000);
    await see("visible");
    expect(time()).toBe("경과 5초");
    expect(clocks()).toBe(1);
    // Starting the tool halfway to the next tick must not restart the clock.
    await pass(500);
    chat.become("running");
    expect(observe).toHaveBeenCalledOnce();
    expect(clocks()).toBe(1);
    await pass(500);
    expect(time()).toBe("경과 6초");
    chat.become("idle");
    expect(clocks()).toBe(0);
    chat.become("closed");
    expect(disconnect).toHaveBeenCalledOnce();
  });

  test("no clock runs when nothing runs or the window is hidden", async () => {
    const clocks = counted();
    const chat = show("idle", 1_000_000);
    await pass(5000);
    expect(time()).toBe("경과 0초");
    expect(clocks()).toBe(0);
    chat.become("running");
    await pass(3000);
    expect(time()).toBe("경과 8초");
    expect(clocks()).toBe(1);
    await see("hidden");
    expect(clocks()).toBe(0);
    await pass(4000);
    expect(time()).toBe("경과 8초");
    // Seen again it is right at once.
    await see("visible");
    expect(time()).toBe("경과 12초");
    chat.become("idle");
    expect(clocks()).toBe(0);
    await pass(9000);
    expect(time()).toBe("경과 12초");
  });
});

test("a cleanup stopped by a used folder names the users and sends the user to the list", async () => {
  const detail = { users: [{ kind: "terminal", id: "t1", name: "zsh" }], total: 1 };
  await act(async () => header(JSON.stringify({ code: "agents.folder_in_use", detail })));
  expect(screen.getByRole("alert")).toHaveTextContent(
    '다른 곳에서 쓰고 있어 작업 폴더를 지우지 않았습니다. 터미널 "zsh"을(를) 끝내거나 다른 폴더로 옮긴 뒤 설정 → 에이전트 → 정리 후보에서 다시 정리하세요.',
  );
});

test("a cleanup stopped because the users could not be read sends the user to the list", async () => {
  await act(async () => header(JSON.stringify({ code: "agents.folder_use_unknown" })));
  expect(screen.getByRole("alert")).toHaveTextContent(
    "작업 폴더를 쓰는 곳이 있는지 확인하지 못해 지우지 않았습니다. 잠시 뒤 설정 → 에이전트 → 정리 후보에서 다시 정리하세요.",
  );
});

test.each(["managed", "directory"] as const)(
  "a %s task linked to a project has no [정리 후보 보기]: it has no work folder to clean up",
  async (location) => {
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <AgentHeader
          task={{ ...task("a", "closed", 1000), location, cleanupError: '{"code":"agents.folder_use_unknown"}' }}
          place="devbox"
          toolName="Codex"
        />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.client.state).toBe("ready"));
    expect(screen.getByRole("alert")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "정리 후보 보기" })).toBeNull();
  },
);

test("ending a worktree task records the folder and branch left alone", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader task={{ ...task("a", "closed"), closedHow: "ended" }} place="fixture" toolName="Codex" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.getByText(/세션만 끝냈습니다/)).toHaveTextContent(/\/fixture\/worktree.*agent\/a 브랜치.*Git 등록/);
});

test.each([
  ["worktree", "폐기"],
  ["project", "끝냄"],
] as const)("a discarded %s task reads %s", async (location, word) => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader
        task={{ ...task("a", "closed", 1000), location, closedHow: "discarded" }}
        place="fixture"
        toolName="Codex"
      />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.getByText(new RegExp(`닫힘 · ${word} ·`))).toBeInTheDocument();
});

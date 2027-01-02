import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { runFixture } from "../runs/test-wire";
import { AgentRow } from "./AgentRow";
import { AgentStateMark } from "./AgentStateMark";
import { AgentHeader } from "./detail/AgentHeader";
import { type AgentTask, STATE_LABEL } from "./model";
import { chatTask, task } from "./test-fixtures";

test("waiting_and_idle_rows_keep_visible_status_with_messages", async () => {
  const wire = new ProjectWire();
  // Both rows carry the same message, so only the state shown next to it tells them apart.
  const message = "pnpm test를 실행할까요?";
  render(
    <RpcProvider client={wire.client}>
      {(
        [
          ["w", "waiting", "input"],
          ["i", "idle", "idle"],
        ] as const
      ).map(([id, state, kind]) => (
        <AgentRow
          key={id}
          task={{ ...task(id, state), attention: { kind, message, atMs: 1 } }}
          selected={id === "w"}
          place="devbox"
          toolName="Claude Code"
          now={1000}
        />
      ))}
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const shown = (id: string, label: string) => {
    const open = screen.getByRole("button", { name: new RegExp(`작업 ${id}(?! 메뉴)`) });
    const name = within(open).getByText(label, { exact: true });
    const note = within(open).getByText(message, { exact: true });
    // The message sits next to the state name; it does not replace it.
    expect(note).not.toBe(name);
    expect(note).not.toContainElement(name);
    expect(name).not.toContainElement(note);
    const mark = name.closest<HTMLElement>("[data-state]");
    return { row: open.closest<HTMLElement>("[data-state]"), mark, icon: mark?.querySelector("svg") };
  };
  const waiting = shown("w", "입력 대기");
  const idle = shown("i", "다음 지시 대기");
  expect(waiting.mark).toHaveAttribute("data-state", "waiting");
  expect(idle.mark).toHaveAttribute("data-state", "idle");
  // The state name is the text; the icon only adds the colour and shape.
  expect(waiting.icon).toHaveAttribute("aria-hidden", "true");
  expect(idle.icon).toHaveAttribute("aria-hidden", "true");
  expect(waiting.icon?.style.color).toBe("var(--warn)");
  expect(idle.icon?.style.color).toBe("var(--fg-muted)");
  expect(waiting.icon?.getAttribute("class")).not.toBe(idle.icon?.getAttribute("class"));
  // Only the waiting row carries the state its band keys on.
  expect(waiting.row).toHaveAttribute("data-state", "waiting");
  expect(idle.row).toHaveAttribute("data-state", "idle");
});

test("restated_attention_messages_leave_only_the_state", async () => {
  const wire = new ProjectWire();
  // The first two are the daemon's own words when it knows nothing more than the state. The last one is the
  // daemon's fallback on a waiting task: the idle words are no repeat of 입력 대기, so they stay.
  const cases = [
    { id: "i", state: "idle", kind: "idle", message: "다음 지시를 기다립니다", shown: false, name: "다음 지시 대기" },
    { id: "w", state: "waiting", kind: "output", message: "입력을 기다립니다", shown: false, name: "입력 대기" },
    { id: "d", state: "idle", kind: "idle", message: "done", shown: true, name: "다음 지시 대기" },
    { id: "b", state: "waiting", kind: "input", message: "Bash: pnpm test", shown: true, name: "입력 대기" },
    { id: "x", state: "waiting", kind: "input", message: "다음 지시를 기다립니다", shown: true, name: "입력 대기" },
  ] as const;
  render(
    <RpcProvider client={wire.client}>
      {cases.map(({ id, state, kind, message }) => {
        const item = { ...task(id, state), attention: { kind, message, atMs: 1 } };
        return (
          <div key={id}>
            <AgentRow task={item} selected={false} place="devbox" toolName="Claude Code" now={1000} />
            <AgentHeader task={item} place="devbox" toolName="Claude Code" />
          </div>
        );
      })}
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  for (const { id, message, shown, name } of cases) {
    const row = screen.getByRole("button", { name: new RegExp(`^작업 ${id} .*devbox`) });
    const header = screen.getByRole("heading", { name: `작업 ${id}` }).closest("header")!;
    for (const surface of [row, header]) {
      expect(within(surface).getByText(name, { exact: true })).toBeInTheDocument();
      if (shown) expect(within(surface).getByText(message, { exact: true })).toBeInTheDocument();
      else expect(within(surface).queryByText(message)).toBeNull();
    }
  }
});

test("state_marks_draw_a_different_icon_for_each_state", () => {
  const states = Object.keys(STATE_LABEL) as AgentTask["state"][];
  render(
    <>
      {states.map((state) => (
        <AgentStateMark key={state} state={state} />
      ))}
    </>,
  );
  const icons = states.map((state) => document.querySelector(`[data-state="${state}"] svg`));
  expect(icons.every(Boolean)).toBe(true);
  // Forced colours take the colour away; the shape still has to tell every state apart.
  expect(new Set(icons.map((icon) => icon?.innerHTML)).size).toBe(states.length);
  expect(new Set(icons.map((icon) => icon?.getAttribute("class"))).size).toBe(states.length);
});

test("running task with queued or pending first instruction displays waiting label instead of running", () => {
  const { rerender } = render(<AgentStateMark state="running" firstInstruction={{ delivery: "queued", atMs: 1 }} />);
  expect(screen.getByText("첫 지시 대기")).toBeInTheDocument();
  rerender(<AgentStateMark state="running" firstInstruction={{ delivery: "pending", atMs: 2 }} />);
  expect(screen.getByText("첫 지시 대기")).toBeInTheDocument();
  rerender(<AgentStateMark state="running" firstInstruction={{ delivery: "delivered", atMs: 3 }} />);
  expect(screen.getByText("실행 중")).toBeInTheDocument();
});

test("selected row uses actual resource/token fields and hides unavailable metrics", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentRow
        task={{ ...task("r"), tokens: { input: 10, output: 20, cacheRead: 30, cacheWrite: 40 }, tokensTruncated: true }}
        selected
        place="devbox"
        toolName="Claude Code"
        now={60001}
        stats={{ id: "r", changedFiles: 2, added: 0, removed: 0, ahead: 1, behind: 3 }}
        resources={{ id: "r", cpuPercent: null, memoryBytes: 1048576 * 64 }}
      />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.getByRole("button", { current: true })).toHaveTextContent("작업 r");
  expect(screen.getByText("변경 2")).toBeInTheDocument();
  expect(screen.getByText("뒤처짐 3")).toBeInTheDocument();
  expect(screen.getByText("메모리 64 MB")).toBeInTheDocument();
  expect(screen.getByText("입력 10")).toBeInTheDocument();
  expect(screen.getByText("출력 20")).toBeInTheDocument();
  expect(screen.getByText("캐시 읽기 30")).toBeInTheDocument();
  expect(screen.getByText("캐시 쓰기 40")).toBeInTheDocument();
  expect(screen.getByText("토큰 기록 일부")).toBeInTheDocument();
  expect(screen.queryByText("토큰 100 (일부)")).toBeNull();
  expect(screen.queryByText(/CPU/)).toBeNull();
});

test("a missing Claude conversation offers explicit recovery choices", async () => {
  const wire = new ProjectWire();
  const item = { ...task("ended", "failed"), reason: "claude_conversation_missing", toolExited: true };
  render(
    <RpcProvider client={wire.client}>
      <AgentRow task={item} selected={false} place="project" toolName="Claude Code" now={1000} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.queryByRole("button", { name: "재개" })).toBeNull();
  expect(screen.getByRole("button", { name: "새 대화로 시작" })).toBeEnabled();
  await userEvent.click(screen.getByRole("button", { name: "목록에서 정리" }));
  await waitFor(() => expect(wire.requests("agents.recover_conversation")).toHaveLength(1));
  expect(wire.request("agents.recover_conversation").params).toEqual({
    id: item.id,
    updatedMs: item.updatedMs,
    action: "archive",
  });
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test.each([
  ["killed:9", /외부에서 종료됨/, "agents.session_missing"],
  ["session_lost", /WSL/, "agents.tool_running"],
] as const)("%s offers resume again after a refusal", async (reason, note, code) => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentRow
        task={{ ...task("f", "failed"), reason, wasChat: reason === "session_lost" }}
        selected={false}
        place="devbox"
        toolName="Claude Code"
        now={1000}
      />
    </RpcProvider>,
  );
  expect(screen.getByText(note)).toBeInTheDocument();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const resume = async (attempt: number) => {
    await userEvent.click(screen.getByRole("button", { name: "재개" }));
    if (reason === "session_lost") {
      await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(attempt));
      await act(async () =>
        wire.reply("agents.terminal_plan", {
          plan: "same",
          generation: 1,
          used: true,
          settingsVersion: 1,
          rights: [],
          rightsKnown: true,
        }),
      );
    }
    await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(attempt));
    expect(wire.request("agents.resume", -1).params).toEqual({
      id: "f",
      ...(reason === "session_lost" && { plan: "same" }),
    });
  };
  await resume(1);
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.resume").id, error: { code } }));
  expect(await screen.findByRole("alert")).toHaveTextContent("재개");
  await resume(2);
  await act(async () => wire.reply("agents.resume", task("f")));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test.each(["codex", "removed-profile"])(
  "%s preserves raw cached-subset counts without inventing a provider total",
  async (profile) => {
    const wire = new ProjectWire();
    render(
      <RpcProvider client={wire.client}>
        <AgentRow
          task={{ ...task("cached"), profile, tokens: { input: 9, output: 3, cacheRead: 4, cacheWrite: 0 } }}
          selected={false}
          place="devbox"
          toolName={profile}
          now={1000}
        />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.client.state).toBe("ready"));
    expect(screen.getByText("입력 9")).toBeInTheDocument();
    expect(screen.getByText("출력 3")).toBeInTheDocument();
    expect(screen.getByText("캐시 읽기 4")).toBeInTheDocument();
    expect(screen.getByText("캐시 쓰기 0")).toBeInTheDocument();
    expect(screen.queryByText("토큰 16")).toBeNull();
    expect(screen.queryByText("토큰 기록 일부")).toBeNull();
  },
);

test("unknown token usage stays hidden even when the record is truncated", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentRow
        task={{ ...task("unknown"), profile: "removed-profile", tokens: null, tokensTruncated: true }}
        selected={false}
        place="devbox"
        toolName="removed-profile"
        now={1000}
      />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(screen.queryByText(/토큰/)).toBeNull();
});

test("row renders diff counts and fetches its own latest test only when visible", async ({ onTestFinished }) => {
  let reportVisibility: (entries: { isIntersecting: boolean }[]) => void = () => {};
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(callback: typeof reportVisibility) {
        reportVisibility = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  onTestFinished(() => {
    vi.unstubAllGlobals();
  });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentRow
        task={task("m")}
        selected={false}
        place="devbox"
        toolName="Claude Code"
        now={1000}
        stats={{ id: "m", changedFiles: 3, added: 18, removed: 4, ahead: 2, behind: 0 }}
      />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  act(() => reportVisibility([{ isIntersecting: true }]));
  await waitFor(() => expect(wire.requests("runtime.runs")).toHaveLength(1));
  expect(wire.request("runtime.runs").params).toEqual({ projectId: "a", agentId: "m", limit: 1 });
  act(() =>
    wire.reply("runtime.runs", {
      rev: "1",
      items: [
        {
          ...runFixture,
          kind: "agentTest",
          agentId: "m",
          state: "exited",
          attemptId: "att-1",
          exit: { attemptId: "att-1", code: 0, endedMs: 2000, by: "wrapper" },
        },
      ],
    }),
  );
  expect(await screen.findByText("지난 검사 성공 · 현재 코드 확인 필요")).toBeInTheDocument();
  expect(screen.getByText("+18 −4")).toBeInTheDocument();
  expect(screen.getByText("커밋 2")).toBeInTheDocument();
});

async function rows(...tasks: AgentTask[]) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      {tasks.map((each) => (
        <AgentRow key={each.id} task={each} selected={false} place="devbox" toolName="Codex" now={1000} />
      ))}
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return (id: string) =>
    screen.getByRole("button", { name: new RegExp(`작업 ${id}(?! 메뉴)`) }).closest("[data-state]")!;
}

test("a conversation has no [재개] and tells what waits and what is not confirmed", async () => {
  const row = await rows(
    { ...chatTask("c"), chat: { generation: 1, process: "off", waiting: 2, unknown: true } },
    {
      ...chatTask("f", "failed"),
      reason: "session_lost",
      attention: { kind: "failed", message: "도구가 죽음", atMs: 1 },
      chat: { generation: 1, process: "off", waiting: 0, unknown: false },
    },
  );
  expect(screen.queryByRole("button", { name: "재개" })).not.toBeInTheDocument();
  expect(row("c")).toHaveTextContent("도구 꺼짐");
  expect(row("c")).toHaveTextContent("전송 예약 2");
  expect(row("c")).toHaveTextContent("전달 확인 안 됨");
  expect(row("f")).toHaveTextContent("답변 중에 도구가 종료되었습니다");
  expect(row("f")).not.toHaveTextContent("도구가 죽음");
  expect(row("f")).not.toHaveTextContent("도구 꺼짐");
  expect(row("f")).not.toHaveTextContent("전송 예약");
});

test("a closed conversation tells of nothing that waits", async () => {
  const row = await rows({
    ...chatTask("c", "closed"),
    chat: { generation: 1, process: "off", waiting: 2, unknown: true },
  });
  expect(row("c")).not.toHaveTextContent("전송 예약");
  expect(row("c")).not.toHaveTextContent("전달 확인 안 됨");
});

test("the header of a failed conversation says why once", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentHeader
        task={{
          ...chatTask("f", "failed"),
          reason: "open_failed",
          attention: { kind: "failed", message: "대화를 열지 못함", atMs: 1 },
        }}
        place="devbox"
        toolName="Codex"
      />
    </RpcProvider>,
  );
  expect(screen.getByRole("alert")).toHaveTextContent("대화를 시작하지 못했습니다");
  expect(screen.queryByText("대화를 열지 못함")).not.toBeInTheDocument();
});

test("the_list_marks_a_delegated_task", async () => {
  const row = await rows(chatTask("a"), { ...chatTask("b"), delegatedBy: "a" }, chatTask("c"));
  expect(row("b")).toHaveTextContent("맡긴 작업");
  expect(row("a")).not.toHaveTextContent("맡긴 작업");
  expect(row("a").nextElementSibling).toBe(row("b"));
  expect(row("b").nextElementSibling).toBe(row("c"));
});

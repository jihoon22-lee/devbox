import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import type { LogLine } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useToasts } from "../../ui";
import { draftOf, takeSent, useDrafts } from "../agents/detail/drafts";
import { ProjectWire, projects } from "../projects/test-wire";
import { sourceTitles } from "./logSelection";
import { QuoteDialog } from "./QuoteDialog";

const agents = vi.hoisted(() => ({ value: null as unknown }));
vi.mock("../agents/AgentData", () => ({ useAgentSummary: () => agents.value }));
const open = vi.hoisted(() => vi.fn());
vi.mock("../../workbench/open", () => ({ openTarget: open }));

const task = (id: string, title: string, over: object = {}) => ({
  id,
  title,
  state: "waiting",
  location: "worktree",
  projectId: "a",
  ...over,
});
const listed = (tasks: object[]) => ({ list: { data: { items: tasks }, error: null }, tasks });
const line = (text: string): LogLine => ({
  src: { kind: "file", path: "/owned/app.log" },
  ts: "2026-12-24T01:02:03+09:00",
  stream: "stderr",
  text,
});
const answer = { text: "출처: /owned/app.log\n> token=[REDACTED]", lines: 1, omitted: 0, masked: 1 };

beforeEach(() => {
  open.mockReset();
  localStorage.clear();
  useToasts.setState({ items: [] });
  useDrafts.setState({ text: {}, revisions: {}, stamps: {}, marks: {}, added: {} });
  agents.value = listed([task("task-one-id", "고치기")]);
});

function setup(projectId = "a") {
  const wire = new ProjectWire();
  const close = vi.fn();
  const ui = () => (
    <RpcProvider client={wire.client}>
      <QuoteDialog picked={{ lines: [line("token=secret-value")], skipped: 0 }} projectId={projectId} onClose={close} />
    </RpcProvider>
  );
  const view = render(ui());
  return { wire, close, user: userEvent.setup(), rerender: () => view.rerender(ui()) };
}
async function answered(wire: ProjectWire, result: object = answer) {
  await waitFor(() => expect(wire.requests("logs.quote")).toHaveLength(1));
  await act(async () => wire.reply("logs.quote", result));
}
const paste = () => screen.getByRole("button", { name: "초안에 붙이기" });

describe("the quote dialog", () => {
  it.each(["공유한 글", ""])("waits for the shared draft %j and pastes the log only once", async (next) => {
    const id = "task-one-id";
    const key = "devbox.agentDrafts";
    useDrafts.getState().set(id, "이전 글");
    const { wire, close } = setup();
    await answered(wire);
    await act(async () => {
      await navigator.locks.request(key, () => {
        fireEvent.click(paste());
        fireEvent.click(paste());
        expect(close).not.toHaveBeenCalled();
        const state = { text: next ? { [id]: next } : {}, marks: {}, stamps: next ? { [id]: "other" } : {} };
        localStorage.setItem(key, JSON.stringify({ state, version: 0 }));
      });
    });
    const expected = (next ? next + "\n\n" : "") + answer.text;
    expect(draftOf(id).text).toBe(expected);
    expect(JSON.parse(localStorage.getItem(key)!).state.text[id]).toBe(expected);
    expect(close).toHaveBeenCalledOnce();
    expect(useToasts.getState().items).toHaveLength(1);
  });

  it("cannot paste a log into a task closed while waiting for the draft lock", async () => {
    const { wire, close, rerender, user } = setup();
    await answered(wire);
    await navigator.locks.request("devbox.agentDrafts", async () => {
      await user.click(paste());
      agents.value = listed([task("task-one-id", "고치기", { state: "closed" })]);
      rerender();
    });
    await act(async () => {});
    expect(useDrafts.getState().text).toEqual({});
    expect(close).not.toHaveBeenCalled();
    expect(useToasts.getState().items).toHaveLength(0);
  });

  it("keeps the log preview on a failed write", async () => {
    const { wire, close, user } = setup();
    await answered(wire);
    vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
      throw new Error("full");
    });
    await user.click(paste());
    expect(screen.getByRole("alert")).toHaveTextContent("공유 초안에 인용을 저장하지 못했습니다.");
    expect(close).not.toHaveBeenCalled();
    expect(useToasts.getState().items).toHaveLength(0);
    expect(useDrafts.getState().text).toEqual({});
    await user.click(paste());
    expect(draftOf("task-one-id").text).toBe(answer.text);
    expect(close).toHaveBeenCalledOnce();
  });

  it("shows the daemon's text as it is and pastes exactly that after one blank line", async () => {
    useDrafts.getState().set("task-one-id", "앞의 지시");
    const { wire, close, user } = setup();
    await answered(wire, { ...answer, omitted: 163 });
    expect(screen.getByTestId("quote-text").textContent).toBe(answer.text);
    expect(screen.getByText("줄 1개 · 가린 곳 1개")).toBeInTheDocument();
    expect(screen.getByText("앞의 163줄을 뺐습니다.")).toBeInTheDocument();
    expect(
      screen.getByText("저장한 비밀 값과 알려진 토큰만 가립니다. 붙이기 전에 글을 확인하세요."),
    ).toBeInTheDocument();
    expect(screen.getByText("보내지 않습니다. 에이전트 작업의 초안 끝에 붙습니다.")).toBeInTheDocument();
    await user.click(paste());
    expect(useDrafts.getState().text["task-one-id"]).toBe(`앞의 지시\n\n${answer.text}`);
    expect(wire.requests("agents.send")).toHaveLength(0);
    expect(close).toHaveBeenCalled();
    const toast = useToasts.getState().items[0]!;
    expect(toast.title).toBe("‘고치기’의 초안에 붙였습니다");
    expect(toast.action!.label).toBe("열기");
    toast.action!.run();
    expect(open).toHaveBeenCalledWith({ kind: "agent", id: "task-one-id" });
  });

  it.each(["opencode", "antigravity"])("pastes only masked text into a %s chat draft", async (profile) => {
    agents.value = listed([task("chat-id", "대화", { profile, mode: "chat" })]);
    const { user, wire } = setup();
    await answered(wire);
    await user.click(paste());
    expect(useDrafts.getState().text["chat-id"]).toBe(answer.text);
    expect(wire.requests("agents.submit")).toHaveLength(0);
    expect(wire.requests("agents.send")).toHaveLength(0);
  });

  it("puts the log's project first and tells equal titles apart, closed tasks left out", async () => {
    agents.value = listed([
      task("other-project", "남의 것", { projectId: "b" }),
      task("aaaaaa-1", "같은 이름"),
      task("bbbbbb-2", "같은 이름"),
      task("closed-one", "닫힌 것", { state: "closed" }),
    ]);
    const { wire } = setup();
    await answered(wire);
    const select = screen.getByRole("combobox", { name: "에이전트 작업" });
    expect([...select.querySelectorAll("option")].map((option) => option.textContent)).toEqual([
      "같은 이름 · aaaaaa",
      "같은 이름 · bbbbbb",
      "남의 것",
    ]);
  });

  it("refuses a task that closed in the meantime", async () => {
    agents.value = listed([task("task-one-id", "고치기"), task("task-two-id", "다른 것")]);
    const { wire, rerender, user } = setup();
    await answered(wire);
    agents.value = listed([task("task-one-id", "고치기", { state: "closed" }), task("task-two-id", "다른 것")]);
    rerender();
    await user.click(paste());
    expect(screen.getByRole("alert")).toHaveTextContent(
      "그사이 닫힌 에이전트 작업입니다. 다른 에이전트 작업을 선택해 주세요.",
    );
    expect(useDrafts.getState().text).toEqual({});
    await user.selectOptions(screen.getByRole("combobox", { name: "에이전트 작업" }), "task-two-id");
    await user.click(paste());
    expect(useDrafts.getState().text["task-two-id"]).toBe(answer.text);
  });

  it("cannot paste while the task list is unread again", async () => {
    const { wire, rerender } = setup();
    await answered(wire);
    agents.value = { list: { data: undefined, error: null }, tasks: [] };
    rerender();
    expect(paste()).toBeDisabled();
  });

  it("puts the tasks of the picked run's project first and names the project of equal titles", async () => {
    agents.value = listed([task("aaaaaa-1", "같은 이름"), task("bbbbbb-2", "같은 이름", { projectId: "b" })]);
    const run = { ...line("x"), src: { kind: "run" as const, runId: "r1" } };
    const wire = new ProjectWire();
    const ui = (shown: boolean) => (
      <RpcProvider client={wire.client}>
        {shown && <QuoteDialog picked={{ lines: [run], skipped: 0 }} onClose={vi.fn()} />}
      </RpcProvider>
    );
    // The dialog opens on a connected app.
    const view = render(ui(false));
    await waitFor(() => expect(wire.client.state).toBe("ready"));
    view.rerender(ui(true));
    await waitFor(() => expect(wire.requests("runtime.get")).toHaveLength(1));
    await act(async () => wire.reply("runtime.get", { run: { defId: "web", projectId: "b" } }));
    await answered(wire);
    await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
    const select = screen.getByRole("combobox", { name: "에이전트 작업" });
    await waitFor(() =>
      expect([...select.querySelectorAll("option")].map((option) => option.textContent)).toEqual([
        "같은 이름 · family",
        "같은 이름 · devbox",
      ]),
    );
    expect(select).toHaveValue("bbbbbb-2");
  });

  it("does not let a draft grow past 64 KiB", async () => {
    const full = "가".repeat(21_844);
    useDrafts.getState().set("task-one-id", full);
    const { wire, close, user } = setup();
    await answered(wire);
    await user.click(paste());
    expect(screen.getByRole("alert")).toHaveTextContent("초안이 너무 깁니다. 초안을 줄인 뒤 다시 붙여 주세요.");
    expect(useDrafts.getState().text["task-one-id"]).toBe(full);
    expect(close).not.toHaveBeenCalled();
  });

  it("says so without a task and keeps the text readable", async () => {
    agents.value = listed([]);
    const { wire } = setup();
    await answered(wire);
    expect(screen.getByText("열린 에이전트 작업이 없습니다. 에이전트 작업을 먼저 시작하세요.")).toBeInTheDocument();
    expect(screen.getByTestId("quote-text").textContent).toBe(answer.text);
    expect(paste()).toBeDisabled();
  });

  it("does not say there is no task while the list is unread or unreadable", async () => {
    agents.value = null;
    const { wire, rerender } = setup();
    await answered(wire);
    expect(screen.getByText("에이전트 작업을 불러오는 중…")).toBeInTheDocument();
    agents.value = { list: { data: undefined, error: new RpcError("internal"), refetch: vi.fn() }, tasks: [] };
    rerender();
    expect(screen.getByRole("button", { name: "다시 확인" })).toBeInTheDocument();
    expect(screen.queryByText(/열린 에이전트 작업이 없습니다/)).toBeNull();
  });

  it("shows no line of the log while the secrets are locked", async () => {
    const { wire } = setup();
    await waitFor(() => expect(wire.requests("logs.quote")).toHaveLength(1));
    expect(screen.getByRole("dialog").textContent).not.toContain("secret-value");
    await act(async () =>
      wire.deliver({ type: "response", id: wire.request("logs.quote").id, error: { code: "secrets_locked" } }),
    );
    expect(screen.getByText("비밀 값을 아직 열지 못했습니다.")).toBeInTheDocument();
    expect(screen.getByRole("dialog").textContent).not.toContain("secret-value");
    expect(screen.queryByTestId("quote-text")).toBeNull();
    expect(screen.queryByRole("button", { name: "초안에 붙이기" })).toBeNull();
    expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
  });

  it("offers to try again after another failure", async () => {
    const { wire, user } = setup();
    await waitFor(() => expect(wire.requests("logs.quote")).toHaveLength(1));
    await act(async () => wire.fail("logs.quote"));
    expect(screen.queryByRole("button", { name: "초안에 붙이기" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "다시 시도" }));
    await waitFor(() => expect(wire.requests("logs.quote")).toHaveLength(2));
  });
});

describe("source titles", () => {
  const runLine = (runId: string): LogLine => ({ ...line("x"), src: { kind: "run", runId } });
  const boxLine: LogLine = { ...line("y"), src: { kind: "container", id: "c1" } };

  it("names runs, containers and files", async () => {
    const wire = new ProjectWire();
    const call = vi
      .spyOn(wire.client, "call")
      .mockImplementation((async (method: string) =>
        method === "runtime.get"
          ? { run: { defId: "web" } }
          : { available: true, items: [{ id: "c1", name: "app-db-1" }] }) as never);
    const titles = await sourceTitles(wire.client, [runLine("r1"), boxLine, line("z"), runLine("r1")]);
    expect(titles.map((title) => title.title)).toEqual(["web 실행", "컨테이너 app-db-1", "/owned/app.log"]);
    expect(call).toHaveBeenCalledTimes(2);
    const mixed = await sourceTitles(wire.client, [runLine("abcdef01-long"), runLine("abcdef02-long")]);
    expect(mixed.map((t) => t.title)).toEqual(["web 실행 · abcdef01", "web 실행 · abcdef02"]);
  });

  it("falls back to the run's ID after 2 seconds", async () => {
    vi.useFakeTimers();
    try {
      const wire = new ProjectWire();
      vi.spyOn(wire.client, "call").mockReturnValue(new Promise(() => {}) as never);
      const titles = sourceTitles(wire.client, [runLine("1a2b3c4d-ffff")]);
      await vi.advanceTimersByTimeAsync(2000);
      expect((await titles)[0]!.title).toBe("실행 1a2b3c4d");
    } finally {
      vi.useRealTimers();
    }
  });
});

it("keeps only the quote when a pending submission is accepted", async () => {
  const id = "task-one-id";
  useDrafts.getState().set(id, "original");
  const sent = draftOf(id);
  const { wire, user } = setup();
  await answered(wire);
  await user.click(paste());
  takeSent(id, sent.text, sent.version);
  expect(draftOf(id).text).toBe(answer.text);
});
it("blocks a cached error and makes the sole replacement selectable", async () => {
  const { wire, user, rerender } = setup();
  await answered(wire);
  const stale = listed([task("task-one-id", "old")]);
  const refetch = vi.fn();
  agents.value = { ...stale, list: { ...stale.list, error: new RpcError("internal"), refetch } };
  rerender();
  expect(paste()).toBeDisabled();
  await user.click(screen.getByRole("button", { name: "다시 확인" }));
  expect(refetch).toHaveBeenCalled();
  agents.value = { tasks: [], list: { data: { items: [] }, error: new RpcError("internal"), refetch } };
  rerender();
  expect(screen.queryByText(/열린 에이전트 작업이 없습니다/)).toBeNull();
  expect(paste()).toBeDisabled();
  agents.value = listed([task("other", "new")]);
  rerender();
  expect(paste()).toBeDisabled();
  const select = screen.getByRole("combobox");
  expect(select).toHaveValue("");
  await user.selectOptions(select, "other");
  await user.click(paste());
  expect(useDrafts.getState().text).toEqual({ other: answer.text });
});

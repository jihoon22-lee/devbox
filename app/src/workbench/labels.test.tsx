import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AgentDataProvider } from "../features/agents/AgentData";
import { AgentPane } from "../features/agents/AgentPane";
import { chatTask, task } from "../features/agents/test-fixtures";
import { renderAgents, settle } from "../features/agents/test-panes";
import { ProjectDataProvider } from "../features/projects/ProjectData";
import { ProjectWire } from "../features/projects/test-wire";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { useLabels } from "./labels";
import { openTarget } from "./open";
import { resetWorkbench } from "./store";
import { type Target, targetKey } from "./target";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
afterEach(cleanup);

const NAMELESS = "에이전트 작업";
/** The names in the row of tabs. */
const names = () =>
  [...screen.getByRole("tablist", { name: "열린 탭" }).querySelectorAll('[role="tab"]')].map((tab) => tab.textContent);
const behind = (...targets: Target[]) =>
  act(async () => {
    for (const target of targets) openTarget(target, { show: "behind" });
  });
const agent = (id: string): Target => ({ kind: "agent", id });
const old = (id: string, title: string) => ({ ...chatTask(id, "closed"), title });

const unlisted = agent("unlisted");
function TabTitle() {
  const labels = useLabels([unlisted]);
  return <h2>{labels.get(targetKey(unlisted))?.title}</h2>;
}

async function staggered(first: "tab" | "pane") {
  const wire = new ProjectWire();
  const contents = (shown: "tab" | "pane" | "both" | "none") => (
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <ProjectDataProvider>
          <AgentDataProvider>
            {(shown === "tab" || shown === "both") && <TabTitle />}
            {(shown === "pane" || shown === "both") && <AgentPane id="unlisted" />}
          </AgentDataProvider>
        </ProjectDataProvider>
      </TooltipProvider>
    </RpcProvider>
  );
  const view = render(contents(first));
  const show = (next: Parameters<typeof contents>[0]) => view.rerender(contents(next));
  const reads = () => wire.requests("agents.get");
  const fail = (code: string) =>
    act(async () => {
      const { id, params } = wire.request("agents.get", -1);
      wire.deliver({ type: "response", id, error: { code, detail: params } });
    });
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => wire.reply("agents.list", { rev: "1", items: [] }));
  await waitFor(() => expect(reads()).toHaveLength(1));
  return { wire, show, reads, fail };
}

test.each(["tab", "pane"] as const)(
  "a missing task stays visible when the %s reads first, until retry",
  async (first) => {
    const { wire, show, reads, fail } = await staggered(first);
    await fail("agents.not_found");
    show("both");
    expect(await screen.findByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
    expect(screen.getByRole("heading", { name: NAMELESS })).toBeVisible();
    expect(reads()).toHaveLength(1);
    await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
    await waitFor(() => expect(reads()).toHaveLength(2));
    await act(async () => wire.reply("agents.get", { ...task("unlisted", "closed"), closedHow: "archived" }));
    expect(await screen.findByText("목록에서 정리한 작업입니다")).toBeVisible();
    expect(await screen.findByRole("heading", { name: "작업 unlisted" })).toBeVisible();
    expect(screen.queryByRole("alert")).toBeNull();
  },
);

test("a missing closed task loses its old title and remains refreshable on invalidation and reopen", async () => {
  const { wire, show, reads, fail } = await staggered("tab");
  await act(async () => wire.reply("agents.get", old("unlisted", "지난 기록")));
  expect(await screen.findByRole("heading", { name: "지난 기록" })).toBeVisible();
  const change = (rev: string) =>
    act(async () => {
      const sub = wire.sent.find((m) => m.topic === "agents.changed")!;
      wire.deliver({ type: "event", subId: sub.id, rev, payload: { id: "unlisted", rev } });
    });
  await change("2");
  await waitFor(() => expect(reads()).toHaveLength(2));
  await fail("agents.task_deleted");
  expect(await screen.findByRole("heading", { name: NAMELESS })).toBeVisible();
  show("both");
  expect(await screen.findByText("기록을 지운 작업입니다.")).toBeVisible();
  expect(reads()).toHaveLength(2);
  await change("3");
  await waitFor(() => expect(reads()).toHaveLength(3));
  await fail("agents.task_deleted");
  show("none");
  show("tab");
  await waitFor(() => expect(reads()).toHaveLength(4));
});

test("a temporary error can be retried by the incoming task pane", async () => {
  const { show, reads, fail } = await staggered("tab");
  await fail("internal");
  show("both");
  await waitFor(() => expect(reads()).toHaveLength(2));
});

test("a tab of a task that the list no longer has is named by the task", async () => {
  const listed = { ...chatTask("now"), title: "지금\u202e 하는 일" };
  const { wire } = await renderAgents([listed], {
    gets: [old("a", "지난주에 한 일"), old("b", "지난\u202e달에 한 일")],
  });
  const answer = wire.handlers["agents.get"]!;
  delete wire.handlers["agents.get"];
  await act(async () => void openTarget({ kind: "page", name: "agents-history" }));
  await behind(agent("now"), agent("a"), agent("b"), { kind: "folder", task: "a" }, agent("gone"));
  const asked = () => wire.requests("agents.get").map((request) => (request.params as { id: string }).id);
  // Once for a task, whatever is open of it, and not for one that the list has.
  await waitFor(() => expect(asked()).toEqual(["a", "b", "gone"]));
  expect(names().slice(1)).toEqual(["지금\\u{202e} 하는 일", NAMELESS, NAMELESS, "폴더", NAMELESS]);
  await act(async () => {
    for (const { id, params } of wire.requests("agents.get")) {
      const result = answer(params as Record<string, unknown>);
      const error = { code: "agents.not_found", detail: params };
      wire.deliver({ type: "response", id, ...(result ? { result } : { error }) });
    }
  });
  await waitFor(() =>
    expect(names().slice(1)).toEqual([
      "지금\\u{202e} 하는 일",
      "지난주에 한 일",
      "지난\\u{202e}달에 한 일",
      "지난주에 한 일 폴더",
      NAMELESS,
    ]),
  );
});

test("a new title and a deleted record change the tab of an old task", async () => {
  const each = old("a", "지난주에 한 일");
  const { wire } = await renderAgents([], { gets: [each] });
  await act(async () => void openTarget({ kind: "page", name: "agents-history" }));
  await behind(agent("a"));
  await waitFor(() => expect(names().at(-1)).toBe("지난주에 한 일"));
  const say = (topic: string, rev: string) =>
    act(async () => {
      const sub = wire.sent.find((message) => message.type === "subscribe" && message.topic === topic)!;
      wire.deliver({ type: "event", subId: sub.id, rev, payload: { ids: ["a"] } });
    });
  each.title = "새 제목";
  await say("agents.changed", "8");
  await waitFor(() => expect(names().at(-1)).toBe("새 제목"));
  delete wire.handlers["agents.get"];
  const before = wire.requests("agents.get").length;
  await say("agents.history_deleted", "9");
  await waitFor(() => expect(names().at(-1)).toBe(NAMELESS));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(before + 1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.get", -1).id,
      error: { code: "agents.not_found", detail: { id: "a" } },
    }),
  );
  await settle();
  await waitFor(() => expect(names().at(-1)).toBe(NAMELESS));
});

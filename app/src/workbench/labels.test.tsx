import { act, cleanup, screen, waitFor } from "@testing-library/react";
import { chatTask } from "../features/agents/test-fixtures";
import { renderAgents, settle } from "../features/agents/test-panes";
import { openTarget } from "./open";
import { resetWorkbench } from "./store";
import type { Target } from "./target";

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

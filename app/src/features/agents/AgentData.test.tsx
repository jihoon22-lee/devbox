import { act, renderHook, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { AgentDataProvider, useAgentData } from "./AgentData";
import { profiles, task } from "./test-fixtures";

function observeAgents(wire: ProjectWire) {
  return renderHook(() => useAgentData(), {
    wrapper: ({ children }) => (
      <RpcProvider client={wire.client}>
        <AgentDataProvider>{children}</AgentDataProvider>
      </RpcProvider>
    ),
  }).result;
}

const notice = {
  id: "a",
  kind: "result",
  mark: "answer",
  atMs: 1,
  seq: 1,
  parentId: null,
  newsId: null,
  request: null,
  requester: null,
  untilMs: null,
  unread: true,
};

test("profile arrivals reuse task groups while a new inbox snapshot updates the unread count and order", async () => {
  const wire = new ProjectWire();
  const result = observeAgents(wire);
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const items = [task("a", "idle"), { ...task("b", "running"), sessionId: null }];
  await act(async () => wire.reply("agents.list", { rev: "1", items, inbox: [notice] }));
  await waitFor(() => expect(result.current.attention).toBe(1));
  const { groups } = result.current;
  expect(groups.map((group) => group.key)).toEqual(["result", "running"]);
  expect(result.current.hookMissing).toBe(false);
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await waitFor(() => expect(result.current.hookMissing).toBe(true));
  expect(result.current.groups).toBe(groups);

  const subId = wire.sent.find((message) => message.topic === "agents.changed")!.id;
  await act(async () => wire.deliver({ type: "event", subId, rev: "2", payload: {} }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(2));
  await act(async () => wire.reply("agents.list", { rev: "2", items, inbox: [{ ...notice, unread: false }] }));
  await waitFor(() => expect(result.current.attention).toBe(0));
  expect(result.current.groups.map((group) => group.key)).toEqual(["running", "idle"]);
  expect(groups[0]!.items[0]!.inbox?.unread).toBe(true);
});

test("hidden windows restore a deferred question on time without counting estimates or read failures", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  try {
    const wire = new ProjectWire();
    const result = observeAgents(wire);
    await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
    const items = [
      task("a", "waiting"),
      task("b", "failed"),
      { ...task("c", "waiting"), attention: { kind: "output", seq: 1, atMs: 1, message: "?" } },
      { ...task("d", "closed"), closedMs: Date.now() - 24 * 3600_000 + 5000 },
    ];
    const inbox = [
      { ...notice, kind: "request", untilMs: Date.now() + 60_000 },
      { ...notice, id: "b", mark: "seen", kind: "failed", unread: false },
    ];
    await act(async () => wire.reply("agents.list", { rev: "1", items, inbox }));
    await waitFor(() => expect(result.current.failed).toBe(true));
    expect(result.current.groups.map((group) => group.key)).toEqual(["estimated", "failed", "snoozed", "closed"]);
    expect(result.current.attention).toBe(0);
    expect(result.current.waiting).toBe(0);
    const hidden = result.current.groups;
    await act(async () => vi.advanceTimersByTimeAsync(10_000));
    expect(result.current.groups).toBe(hidden);
    await act(async () => vi.advanceTimersByTimeAsync(51_000));
    expect(result.current.groups.map((group) => group.key)).toEqual(["attention", "estimated", "failed"]);
    expect(result.current.attention).toBe(1);
    expect(result.current.waiting).toBe(1);
    expect(wire.requests("agents.list")).toHaveLength(1);
  } finally {
    visibility.mockRestore();
    vi.useRealTimers();
  }
});

test("return from a suspended window rechecks an expired snooze even before its timer fires", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  try {
    const wire = new ProjectWire();
    const result = observeAgents(wire);
    await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
    const items = [task("a", "waiting")];
    const inbox = [{ ...notice, kind: "request", untilMs: Date.now() + 60_000 }];
    await act(async () => wire.reply("agents.list", { rev: "1", items, inbox }));
    await waitFor(() => expect(result.current.groups[0]?.key).toBe("snoozed"));
    await act(async () => {
      vi.setSystemTime(Date.now() + 120_000);
      visibility.mockReturnValue("visible");
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(result.current.waiting).toBe(1);
    expect(result.current.groups[0]?.key).toBe("attention");
  } finally {
    visibility.mockRestore();
    vi.useRealTimers();
  }
});

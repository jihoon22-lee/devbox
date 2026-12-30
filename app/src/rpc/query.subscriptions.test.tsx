import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { type ReactNode, StrictMode } from "react";
import { AgentDataProvider } from "../features/agents/AgentData";
import { useAgentsData } from "../features/agents/hooks";
import { memoryJournal } from "../features/documents/offlineJournal";
import { NotePane } from "../features/notes/NotePane";
import { NotesRoute } from "../features/notes/NotesRoute";
import { NotesSession } from "../features/notes/session";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire } from "../features/projects/test-wire";
import { BottomLogs } from "../features/runs/BottomLogs";
import { runFixture } from "../features/runs/test-wire";
import { AgentCleanup } from "../features/settings/AgentCleanup";
import { TooltipProvider } from "../ui";
import type { Topics } from "./gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "./query";
import { RpcProvider, useRpcSession } from "./RpcProvider";

// The terminal probes canvas support on import. This fixture only tests subscriptions.
vi.hoisted(() => vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null));

class Wire extends ProjectWire {
  override deliver(msg: unknown) {
    if (msg && typeof msg === "object" && "type" in msg && msg.type === "subscribed") return;
    super.deliver(msg);
  }
  subscriptions(topic: keyof Topics) {
    return this.sent.filter((msg) => msg.topic === topic).map(({ id }) => id);
  }
  get runtime() {
    return this.subscriptions("runtime.changed").at(-1);
  }
  event(rev: string, subId = this.runtime) {
    this.deliver({ type: "event", subId, rev, payload: { projectId: "p", rev } });
  }
  confirm(id: unknown) {
    super.deliver({ type: "subscribed", id, subId: id, rev: "1" });
  }
  async ack(id: unknown) {
    await step(() => this.confirm(id));
  }
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  useCurrentProject.getState().set(undefined);
  vi.useRealTimers();
});

async function step(action?: () => void) {
  await act(async () => {
    action?.();
    await vi.advanceTimersByTimeAsync(1);
  });
}

async function ready(wire = new Wire()) {
  const page = (body?: ReactNode) => <RpcProvider client={wire.client}>{body}</RpcProvider>;
  const view = render(page());
  await step();
  expect(wire.client.state).toBe("ready");
  return { wire, show: (body?: ReactNode) => view.rerender(page(body)) };
}

test.each(["initial", "remount"])(
  "a delayed %s ACK cannot cancel the selected cleanup candidates recheck",
  async (mode) => {
    const { wire, show } = await ready();
    useCurrentProject.getState().set("owned");
    const panel = <AgentCleanup projectId="owned" />;
    const method = "agents.cleanup_candidates";
    const subscription = () => wire.subscriptions("agents.changed").at(-1);
    show(panel);
    if (mode === "remount") await wire.ack(subscription());
    await step(() => wire.reply(method, { worktrees: [], branches: ["agent/closed"] }));
    if (mode === "remount") {
      show();
      show(panel);
      // The cleanup list is read again on every mount; a press waits for that read.
      await step(() => wire.reply(method, { worktrees: [], branches: ["agent/closed"] }));
    }
    fireEvent.click(screen.getByRole("checkbox", { name: "agent/closed" }));
    fireEvent.click(screen.getByRole("button", { name: "선택 항목 정리" }));
    const recheck = wire.request(method, -1);
    expect(wire.requests(method).length).toBeGreaterThan(1);
    expect(screen.queryByRole("dialog")).toBeNull();
    await wire.ack(subscription());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(wire.sent).not.toContainEqual({ type: "cancel", id: recheck.id });
    await step(() => wire.reply(method, { worktrees: [], branches: [] }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText(/정리 후보가 바뀌었습니다/)).toBeVisible();
    expect(wire.requests("agents.cleanup")).toHaveLength(0);
  },
);

test("the notes list and the open note share one tree refresh and still refresh backlinks", async () => {
  const { wire, show } = await ready();
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(350);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(280);
  show(
    <TooltipProvider>
      <NotesSession journal={memoryJournal()} windowId="fixture" />
      <NotesRoute />
      <NotePane path="fixture.md" />
    </TooltipProvider>,
  );
  expect(wire.requests("notes.tree")).toHaveLength(1);
  await act(async () => vi.dynamicImportSettled());
  expect(wire.requests("notes.backlinks")).toHaveLength(1);
  expect(wire.subscriptions("notes.changed")).toHaveLength(1);
  await wire.ack(wire.subscriptions("notes.changed")[0]);
  expect(wire.requests("notes.tree")).toHaveLength(2);
  expect(wire.requests("notes.backlinks")).toHaveLength(2);
  await step(() =>
    wire.reply("notes.tree", {
      rev: "2",
      items: [{ path: "fixture.md", dir: false, title: "updated title" }],
      nextCursor: null,
      truncated: false,
    }),
  );
  expect(screen.getByRole("heading", { name: "updated title" })).toBeVisible();
});

function AgentMetrics() {
  useAgentsData();
  return null;
}

test.each(["partial", "exact"])(
  "agents and bottom logs share one latest-run refresh with the %s filter first",
  async (first) => {
    const { wire, show } = await ready();
    useCurrentProject.getState().set("p");
    show(
      <AgentDataProvider>
        {first === "partial" && <AgentMetrics />}
        <BottomLogs />
        {first === "exact" && <AgentMetrics />}
      </AgentDataProvider>,
    );
    expect(wire.subscriptions("runtime.changed")).toHaveLength(1);
    expect(wire.requests("runtime.runs")).toHaveLength(1);
    await wire.ack(wire.runtime);
    expect(wire.requests("runtime.runs")).toHaveLength(2);
    await step(() => wire.reply("runtime.runs", { rev: "2", items: [runFixture] }));
    expect(wire.requests("logs.open")).toHaveLength(1);
  },
);

function Recent({ projectId }: { projectId: string }) {
  const runs = useRpcQuery("runtime.runs", { projectId, limit: 1 });
  return (
    <span>
      {projectId}/{runs.data?.rev}
    </span>
  );
}

function RuntimeWatch({ projectId }: { projectId?: string }) {
  useTopicInvalidation("runtime.changed", [["runtime.runs", projectId ? { projectId, limit: 1 } : { limit: 1 }]]);
  return null;
}

test("adding and dropping overlapping filters refreshes only keys that lost coverage", async () => {
  const { wire, show } = await ready();
  const watch = (all: boolean, exact: boolean) =>
    show(
      <>
        <Recent projectId="p" />
        <Recent projectId="q" />
        {exact && <RuntimeWatch projectId="p" />}
        {all && <RuntimeWatch />}
      </>,
    );
  const counts = () =>
    ["p", "q"].map(
      (projectId) =>
        wire.requests("runtime.runs").filter((m) => (m.params as { projectId: string }).projectId === projectId).length,
    );
  watch(false, true);
  await wire.ack(wire.runtime);
  expect(counts()).toEqual([2, 1]);
  watch(true, true);
  await step();
  expect(counts()).toEqual([2, 2]);
  watch(false, true);
  watch(true, true);
  await step();
  expect(counts()).toEqual([2, 3]);
  watch(true, false);
  watch(true, true);
  await step();
  expect(counts()).toEqual([2, 3]);
  watch(false, false);
  watch(true, false);
  await wire.ack(wire.runtime);
  expect(counts()).toEqual([3, 4]);
});

test("an overlapping member keeps the pending event read, while an explicit resync replaces it", async () => {
  const { wire, show } = await ready();
  const page = (exact: boolean, all: boolean) => (
    <>
      <Recent projectId="p" />
      {exact && <RuntimeWatch projectId="p" />}
      {all && <RuntimeWatch />}
    </>
  );
  show(page(true, false));
  const first = wire.runtime;
  await wire.ack(first);
  await step(() => wire.event("4"));
  expect(wire.requests("runtime.runs")).toHaveLength(3);
  show(page(true, true));
  await step();
  expect(wire.requests("runtime.runs")).toHaveLength(3);
  show(page(false, true));
  await step(() => wire.deliver({ type: "resync", subId: first }));
  expect(wire.requests("runtime.runs")).toHaveLength(4);
  await step(() => wire.reply("runtime.runs", { rev: "5", items: [] }));
  await step(() =>
    wire.deliver({ type: "response", id: wire.request("runtime.runs", 2).id, result: { rev: "4", items: [] } }),
  );
  expect(screen.getByText("p/5")).toBeVisible();
});

test.each(["method_not_found", "internal"])(
  "a rejected registration (%s) cannot reuse an ACK from the previous connection",
  async (code) => {
    const { wire, show } = await ready();
    const page = (summary: boolean) => (
      <>
        <Recent projectId="p" />
        <RuntimeWatch projectId="p" />
        {summary && <RuntimeSummary />}
      </>
    );
    show(page(false));
    await wire.ack(wire.runtime);
    await step(() => wire.reply("runtime.runs", { rev: "2", items: [] }));
    await step(() => wire.close());
    await step(() => wire.connect());
    expect(wire.requests("runtime.runs")).toHaveLength(2);
    await step(() => wire.deliver({ type: "response", id: wire.runtime, error: { code } }));
    expect(wire.requests("runtime.runs")).toHaveLength(3);
    await step(() => wire.reply("runtime.runs", { rev: "3", items: [] }));
    show(page(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(wire.requests("runtime.runs")).toHaveLength(3);
    expect(wire.requests("runtime.summary")).toHaveLength(1);
    if (code === "method_not_found") {
      expect(wire.client.diagnostics().subscriptions.rejected).toBe(1);
      await step(() => wire.close());
      await step(() => wire.connect());
    }
    await wire.ack(wire.runtime);
    expect(wire.requests("runtime.summary")).toHaveLength(2);
    expect(wire.requests("runtime.runs")).toHaveLength(4);
    await step(() => wire.reply("runtime.runs", { rev: "4", items: [] }));
    expect(screen.getByText("p/4")).toBeVisible();
  },
);

test("StrictMode disposal and a cancelled refresh leave an inactive key stale until it returns", async () => {
  const { wire, show } = await ready();
  const page = (visible: boolean) => (
    <StrictMode>
      <RuntimeWatch />
      {visible && <Recent projectId="p" />}
      {visible && <RuntimeWatch projectId="p" />}
    </StrictMode>
  );
  show(page(true));
  const first = wire.requests("runtime.runs").length;
  await step(() => wire.reply("runtime.runs", { rev: "1", items: [] }));
  for (const id of wire.subscriptions("runtime.changed")) await wire.ack(id);
  expect(wire.client.diagnostics().subscriptions.active).toBe(1);
  expect(wire.requests("runtime.runs")).toHaveLength(first + 1);
  const old = wire.request("runtime.runs", -1);
  show(page(false));
  await step();
  expect(wire.client.diagnostics().subscriptions.active).toBe(1);
  expect(wire.sent).toContainEqual({ type: "cancel", id: old.id });
  show(page(true));
  const after = wire.requests("runtime.runs").length;
  expect(after).toBeGreaterThan(first + 1);
  await step();
  expect(wire.client.diagnostics().subscriptions.active).toBe(1);
  expect(wire.requests("runtime.runs")).toHaveLength(after);
  await step(() => wire.reply("runtime.runs", { rev: "3", items: [] }));
  await step(() => wire.deliver({ type: "response", id: old.id, result: { rev: "2", items: [] } }));
  expect(screen.getByText("p/3")).toBeVisible();
});

function SharedStatus({ partial = false }: { partial?: boolean }) {
  const runs = useRpcQuery("runtime.runs", { projectId: "p", limit: 1 }, { enabled: !partial });
  const schedules = useRpcQuery("runtime.schedules", { projectId: "p" }, { enabled: !partial });
  useTopicInvalidation("runtime.changed", [
    ["runtime.runs", partial ? { limit: 1 } : { projectId: "p", limit: 1 }],
    partial ? ["runtime.schedules"] : ["runtime.schedules", { projectId: "p" }],
  ]);
  return partial ? null : (
    <span>
      {runs.data?.rev}/{schedules.data?.items[0]?.id}
    </span>
  );
}

async function sharedStatus() {
  const { wire, show } = await ready();
  const page = (active: boolean) => (
    <>
      <SharedStatus partial />
      {active && <SharedStatus />}
    </>
  );
  show(page(true));
  expect(wire.subscriptions("runtime.changed")).toHaveLength(1);
  await wire.ack(wire.runtime);
  const counts = () => [wire.requests("runtime.runs").length, wire.requests("runtime.schedules").length];
  expect(counts()).toEqual([2, 2]);
  const event = (rev: string) => wire.event(rev);
  const reply = (i: number, rev: string) =>
    step(() => {
      wire.deliver({ type: "response", id: wire.request("runtime.runs", i).id, result: { rev, items: [] } });
      wire.deliver({ type: "response", id: wire.request("runtime.schedules", i).id, result: { items: [{ id: rev }] } });
    });
  return { wire, counts, event, reply, toggle: (active: boolean) => show(page(active)) };
}

test.each(["together", "pending", "settled"])(
  "replaying the same event to shared observers (%s) replaces an ACK read only once",
  async (timing) => {
    const { counts, event, reply } = await sharedStatus();
    await step(() => {
      event("3");
      if (timing === "together") event("3");
    });
    if (timing === "settled") await reply(2, "3");
    if (timing !== "together") await step(() => event("3"));
    expect(counts()).toEqual([3, 3]);
    if (timing !== "settled") await reply(2, "3");
    await reply(1, "2");
    await reply(0, "1");
    expect(screen.getByText("3/3")).toBeVisible();
    await step(() => event("4"));
    expect(counts()).toEqual([4, 4]);
    await reply(3, "4");
    expect(screen.getByText("4/4")).toBeVisible();
  },
);

test("an event received by a remaining watch while the view is inactive is read when it returns", async () => {
  const { wire, counts, event, reply, toggle } = await sharedStatus();
  await reply(1, "2");
  toggle(false);
  await step(() => event("3"));
  expect(counts()).toEqual([2, 2]);
  toggle(true);
  await step();
  expect(wire.subscriptions("runtime.changed")).toHaveLength(1);
  expect(counts()).toEqual([3, 3]);
  await reply(2, "3");
  await reply(0, "1");
  expect(screen.getByText("3/3")).toBeVisible();
});

test("a failed event refresh can recover on replay", async () => {
  const { wire, counts, event, reply } = await sharedStatus();
  await step(() => event("3"));
  await step(() => {
    wire.fail("runtime.runs");
    wire.fail("runtime.schedules");
  });
  await step(() => event("3"));
  expect(counts()).toEqual([4, 4]);
  await reply(3, "3");
  expect(screen.getByText("3/3")).toBeVisible();
});

test("ACK and both event copies in one turn start one replacement per key", async () => {
  const { wire, show } = await ready();
  show(
    <>
      <SharedStatus partial />
      <SharedStatus />
    </>,
  );
  await step(() => {
    wire.confirm(wire.runtime);
    wire.event("3");
    wire.event("3");
  });
  expect(wire.requests("runtime.runs")).toHaveLength(2);
  expect(wire.requests("runtime.schedules")).toHaveLength(2);
});

test("a higher cached revision survives both event copies while schedules still refresh once", async () => {
  const { wire, counts, event, reply } = await sharedStatus();
  await reply(1, "8");
  await step(() => event("7"));
  await step(() => event("7"));
  expect(counts()).toEqual([2, 3]);
  await step(() => wire.reply("runtime.schedules", { items: [{ id: "now" }] }));
  expect(screen.getByText("8/now")).toBeVisible();
});

test("a replay can still recover an explicitly cancelled event read", async () => {
  const { wire, show } = await ready();
  let cancel!: () => Promise<void>;
  function Panel() {
    const { qc } = useRpcSession();
    cancel = () => qc.cancelQueries({ queryKey: ["runtime.runs"] });
    return (
      <>
        <SharedStatus partial />
        <SharedStatus />
      </>
    );
  }
  show(<Panel />);
  expect(wire.subscriptions("runtime.changed")).toHaveLength(1);
  await wire.ack(wire.runtime);
  await step(() => wire.reply("runtime.runs", { rev: "1", items: [] }));
  await step(() => wire.event("2"));
  await act(async () => cancel());
  await step(() => wire.event("2"));
  expect(wire.requests("runtime.runs")).toHaveLength(4);
  expect(wire.requests("runtime.schedules")).toHaveLength(3);
});

// The daemon queues a change only for subscriptions that exist when it is
// published. A later subscription ACK can overtake the earlier queued event.
test.each(["on join", "next tick", "after departure", "after event"])(
  "a queued agent event reaches bottom logs even after the agent view leaves (first reply %s)",
  async (when) => {
    const { wire, show } = await ready();
    useCurrentProject.getState().set("p");
    const page = (agents: boolean, logs: boolean) => (
      <AgentDataProvider>
        {agents && <AgentMetrics />}
        {logs && <BottomLogs />}
      </AgentDataProvider>
    );
    show(page(true, false));
    const [first] = wire.subscriptions("runtime.changed");
    await wire.ack(first);
    show(page(true, true));
    await step();
    const method = "runtime.runs";
    expect(wire.requests(method)).toHaveLength(1);
    const old = () =>
      step(() => wire.deliver({ type: "response", id: wire.request(method).id, result: { rev: "1", items: [] } }));
    if (when === "on join") await old();
    for (const id of wire.subscriptions("runtime.changed").slice(1)) await wire.ack(id);
    await step();
    if (when === "next tick") await old();
    show(page(false, true));
    if (when === "after departure") await old();
    await step(() => wire.event("2", first));
    if (when === "after event") await old();
    expect(wire.requests(method)).toHaveLength(2);
    await step(() => wire.reply(method, { rev: "2", items: [runFixture] }));
    expect(wire.requests("logs.open")).toHaveLength(1);
    expect(wire.request("logs.open").params).toMatchObject({ sources: [{ kind: "run", runId: runFixture.id }] });
  },
);

function RuntimeSummary() {
  useRpcQuery("runtime.summary", {}, { staleTime: 0 });
  useTopicInvalidation("runtime.changed", [["runtime.summary", {}]]);
  return null;
}

test("an already subscribed status summary refreshes only newly joined keys, including warm re-entry", async () => {
  const { wire, show } = await ready();
  useCurrentProject.getState().set("p");
  const page = (logs: boolean) => (
    <>
      <RuntimeSummary />
      {logs && <BottomLogs />}
    </>
  );
  show(page(false));
  await wire.ack(wire.runtime);
  await step(() => wire.reply("runtime.summary", { rev: "1", active: 0 }));
  const summary = wire.requests("runtime.summary").length;
  show(page(true));
  await step();
  await step(() => wire.reply("runtime.runs", { rev: "1", items: [] }));
  expect(wire.requests("runtime.summary")).toHaveLength(summary);
  const before = wire.requests("runtime.runs").length;
  expect(before).toBeLessThanOrEqual(2);
  show(page(false));
  await step(() => wire.event("2"));
  expect(wire.requests("runtime.summary")).toHaveLength(summary + 1);
  expect(wire.requests("runtime.runs")).toHaveLength(before);
  show(page(true));
  await step();
  expect(wire.subscriptions("runtime.changed")).toHaveLength(1);
  expect(wire.requests("runtime.runs")).toHaveLength(before + 1);
  expect(wire.requests("runtime.summary")).toHaveLength(summary + 1);
  await step(() => wire.reply("runtime.runs", { rev: "2", items: [runFixture] }));
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test("ACK uses current filters when members join and leave during registration", async () => {
  const { wire, show } = await ready();
  const page = (p: boolean, q: boolean) => (
    <>
      <Recent projectId="p" />
      <Recent projectId="q" />
      {p && <RuntimeWatch projectId="p" />}
      {q && <RuntimeWatch projectId="q" />}
    </>
  );
  show(page(true, false));
  const first = wire.runtime;
  show(page(true, true));
  show(page(false, true));
  await step();
  expect(wire.requests("runtime.runs")).toHaveLength(2);
  await wire.ack(first);
  expect(wire.requests("runtime.runs")).toHaveLength(3);
  expect(wire.request("runtime.runs", -1).params).toEqual({ projectId: "q", limit: 1 });
  show();
  expect(wire.sent).toContainEqual({ type: "unsubscribe", subId: first });
});

test("synchronous ACK sees the first member and shared filters are removed by membership, not array identity", async () => {
  class Immediate extends Wire {
    override send(frame: Uint8Array) {
      super.send(frame);
      const last = this.sent.at(-1)!;
      if (last.type === "subscribe") this.confirm(last.id);
    }
  }
  const { wire, show } = await ready(new Immediate());
  const keys = [["runtime.runs", { limit: 1 }]] as const;
  function Watch() {
    useTopicInvalidation("runtime.changed", keys);
    return null;
  }
  const page = (first: boolean) => (
    <>
      <Recent projectId="p" />
      {first && <Watch />}
      <Watch />
    </>
  );
  show(page(true));
  await step();
  expect(wire.requests("runtime.runs")).toHaveLength(2);
  const shared = wire.runtime;
  const direct = vi.fn();
  const off = wire.client.subscribe("runtime.changed", direct, vi.fn());
  const independent = wire.runtime;
  show(page(false));
  await step(() => wire.event("2", shared));
  expect(wire.requests("runtime.runs")).toHaveLength(3);
  expect(direct).not.toHaveBeenCalled();
  show();
  expect(wire.sent).toContainEqual({ type: "unsubscribe", subId: shared });
  await step(() => wire.event("3", independent));
  expect(direct).toHaveBeenCalledExactlyOnceWith("3", { projectId: "p", rev: "3" });
  off();
});

test("when filters one member, but a reconnect refreshes both", async () => {
  const { wire, show } = await ready();
  function Watch() {
    useTopicInvalidation("runtime.changed", [["runtime.runs", { projectId: "p" }]], () => false);
    useTopicInvalidation("runtime.changed", [["runtime.runs", { projectId: "q" }]]);
    return null;
  }
  show(
    <>
      <Recent projectId="p" />
      <Recent projectId="q" />
      <Watch />
    </>,
  );
  await wire.ack(wire.runtime);
  const count = (id: string) =>
    wire.requests("runtime.runs").filter((r) => (r.params as { projectId: string }).projectId === id).length;
  const before = count("p");
  await step(() => wire.event("2"));
  expect(count("p")).toBe(before);
  expect(count("q")).toBe(before + 1);
  await step(() => wire.close());
  await step(() => wire.connect());
  await wire.ack(wire.runtime);
  expect(count("p")).toBe(before + 1);
  expect(count("q")).toBe(before + 2);
});

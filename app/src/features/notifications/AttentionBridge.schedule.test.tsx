import { act, cleanup, render, waitFor } from "@testing-library/react";
import { decodeFrame } from "../../rpc/frame";
import type { Notification } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { AgentDataProvider } from "../agents/AgentData";
import { ProjectWire } from "../projects/test-wire";
import { AttentionBridge } from "./AttentionBridge";
import { nativeAttention } from "./native";
import { NOTICE_LIMIT, useNotifications } from "./store";

vi.mock("./native", () => ({ nativeAttention: vi.fn(), nativeBadge: vi.fn() }));
afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  vi.clearAllMocks();
});

const method = "runtime.pending_schedule_notices";
const store = useNotifications.getState;
const pending = (id: string): Notification => ({
  id,
  projectId: "p",
  task: "검사",
  runId: null,
  reason: "schedule_trust_required",
});
const announced = () => vi.mocked(nativeAttention).mock.calls.map(([a]) => a.id);

class Wire extends ProjectWire {
  hold = false;
  daemon = "one";
  override send(frame: Uint8Array) {
    const msg = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
    if (msg.type === "hello") {
      this.sent.push(msg);
      queueMicrotask(() => this.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId: this.daemon }));
    } else if (msg.topic === "notify.raised" && this.hold) this.sent.push(msg);
    else super.send(frame);
  }
  get subscriptions() {
    return this.sent.filter((m) => m.topic === "notify.raised");
  }
  get subId() {
    return this.subscriptions.at(-1)!.id;
  }
  resync() {
    this.deliver({ type: "resync", subId: this.subId });
  }
  emit(payload: Notification) {
    this.deliver({ type: "event", subId: this.subId, rev: "2", payload });
  }
  snapshot(...items: Notification[]) {
    return act(async () => this.reply(method, { items }));
  }
  async reconnect(daemon = this.daemon) {
    this.daemon = daemon;
    await act(async () => this.close());
    await act(async () => this.connect());
  }
}

async function mount(enabled = true, wire = new Wire()) {
  const tree = (show: boolean) => (
    <RpcProvider client={wire.client}>
      <AgentDataProvider>{show && <AttentionBridge />}</AgentDataProvider>
    </RpcProvider>
  );
  const view = render(tree(enabled));
  await act(async () => {});
  return { wire, show: (visible: boolean) => view.rerender(tree(visible)), unmount: view.unmount };
}

test("snapshot and live schedule alerts share identity, navigation and read history across reconnects", async () => {
  const { wire, show } = await mount();
  expect(wire.requests(method)).toHaveLength(1);
  expect(wire.request(method).params).toEqual({});
  const first = pending("first");
  const second = pending("second");
  act(() => wire.emit(first));
  store().markAllRead();
  await wire.snapshot(first, second, second, { ...pending("failure"), reason: "schedule_failed" });
  act(() => wire.emit(second));
  expect(announced()).toEqual(["first", "second"]);
  expect(store().scheduleReceipts).toEqual(["second", "first"]);
  const target = { to: "/runs", search: { projectId: "p", task: "검사" } };
  const content = { id: "second", title: "예약 실행 승인 필요", body: "검사", target };
  expect(nativeAttention).toHaveBeenLastCalledWith({ ...content, visible: false });
  expect(store().items).toMatchObject([
    { ...content, key: "run:second", read: false },
    { key: "run:first", read: true },
  ]);
  store().markAllRead();
  const read = store().items;
  await wire.reconnect();
  await wire.snapshot(first, second);
  expect(store().items).toBe(read);
  store().clear();
  await wire.reconnect("two");
  await wire.snapshot(first, second);
  show(false);
  await act(async () => show(true));
  await wire.snapshot(first, second);
  expect(store().items).toHaveLength(0);
  expect(announced()).toEqual(["first", "second"]);
  await act(async () => wire.resync());
  await wire.snapshot(pending("after-approval"));
  expect(announced()).toEqual(["first", "second", "after-approval"]);
  expect(store().unread).toBe(1);
  expect(wire.requests(method)).toHaveLength(5);
  expect(wire.sent.filter((m) => String(m.method).match(/^(runtime\.|projects\.trust)/)).map((m) => m.method)).toEqual(
    Array(5).fill(method),
  );
});

test("a personal schedule that changed is told once, by its name and its owner", async () => {
  const { wire } = await mount();
  const told: Notification = { ...pending("schedule-personal-nightly-1000"), projectId: null, task: "nightly" };
  act(() => wire.emit(told));
  await wire.snapshot(told);
  const notice = {
    id: "schedule-personal-nightly-1000",
    title: "내용이 바뀐 예약을 실행하지 않음",
    body: "nightly",
    target: { to: "/runs", search: { owner: "personal", task: "nightly" } },
  };
  expect(nativeAttention).toHaveBeenCalledExactlyOnceWith({ ...notice, visible: false });
  await wire.reconnect();
  await wire.snapshot(told);
  await wire.reconnect("two");
  await wire.snapshot(told);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  expect(store().items).toMatchObject([notice]);
  // A schedule of the same name in a project is another one.
  act(() => wire.emit({ ...pending("schedule-p-nightly-1000"), task: "nightly" }));
  expect(store().items).toMatchObject([
    { title: "예약 실행 승인 필요", target: { search: { projectId: "p", task: "nightly" } } },
    notice,
  ]);
});

test("a late mount waits for the subscription ACK even when the session is already ready", async () => {
  const { wire, show } = await mount(false);
  expect(wire.client.state).toBe("ready");
  wire.hold = true;
  await act(async () => show(true));
  expect(wire.requests(method)).toHaveLength(0);
  await act(async () => wire.deliver({ type: "subscribed", id: wire.subId, subId: wire.subId, rev: "4" }));
  expect(wire.requests(method)).toHaveLength(1);
  await wire.snapshot(pending("before-ack"));
  expect(announced()).toEqual(["before-ack"]);
});

test("temporary subscription failure waits for retry and recovers exactly once", async () => {
  const wire = new Wire();
  wire.hold = true;
  await mount(true, wire);
  await act(async () => wire.deliver({ type: "response", id: wire.subId, error: { code: "internal" } }));
  expect(wire.client.state).toBe("ready");
  expect(wire.requests(method)).toHaveLength(0);
  wire.hold = false;
  await waitFor(() => expect(wire.subscriptions).toHaveLength(2));
  expect(wire.requests(method)).toHaveLength(1);
  await wire.snapshot(pending("retry"));
  expect(announced()).toEqual(["retry"]);
});

test("resync bursts supersede an in-flight list and a failed read waits for another signal", async () => {
  const { wire } = await mount();
  await act(async () => {
    for (let i = 0; i < 25; i++) wire.resync();
  });
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request(method).id, result: { items: [pending("old")] } }),
  );
  expect(announced()).toEqual([]);
  expect(wire.requests(method)).toHaveLength(2);
  await act(async () => wire.fail(method));
  expect(wire.requests(method)).toHaveLength(2);
  await act(async () => wire.resync());
  await wire.snapshot(pending("current"));
  expect(announced()).toEqual(["current"]);
  expect(wire.requests(method)).toHaveLength(3);
});

test("late replies from a previous daemon and an unmounted bridge cannot display notices", async () => {
  const { wire, show } = await mount();
  const previous = wire.request(method).id;
  await wire.reconnect("two");
  expect(wire.requests(method)).toHaveLength(2);
  await act(async () => wire.deliver({ type: "response", id: previous, result: { items: [pending("old")] } }));
  await wire.snapshot(pending("new"));
  await act(async () => wire.resync());
  expect(wire.requests(method)).toHaveLength(3);
  show(false);
  await wire.snapshot(pending("unmounted"));
  expect(announced()).toEqual(["new"]);
  expect(store().items.map((n) => n.id)).toEqual(["new"]);
});

test("a whole batch checks the original read history before evicting anything and publishes once", async () => {
  const { wire } = await mount();
  store().pushOnce({ key: "run:read", kind: "run", title: "예약 실행 승인 필요", body: "검사" });
  for (let i = 1; i < NOTICE_LIMIT; i++) store().push({ key: `e${i}`, kind: "error", title: "오류", body: "" });
  store().markAllRead();
  await useNotifications.persist.rehydrate();
  const changed = vi.fn();
  const off = useNotifications.subscribe(changed);
  try {
    const batch = Array.from({ length: NOTICE_LIMIT }, (_, i) => pending(String(i)));
    await wire.snapshot(...batch, pending("read"));
    expect(changed).toHaveBeenCalledTimes(1);
    expect(announced()).toEqual(batch.map((item) => item.id));
    expect(store().scheduleReceipts).toEqual(announced());
    expect(store().unread).toBe(NOTICE_LIMIT);
    expect(store().items.some((n) => n.key === "run:read")).toBe(false);
  } finally {
    off();
  }
});

test("a new client remembers hydrated history cleared while the first snapshot is in flight", async () => {
  const old = pending("saved");
  const first = await mount();
  await first.wire.snapshot(old);
  store().markAllRead();
  first.unmount();
  await useNotifications.persist.rehydrate();
  const { wire } = await mount();
  expect(store().items[0]?.read).toBe(true);
  store().clear();
  await wire.snapshot(old);
  act(() => wire.emit(old));
  expect(store().items).toHaveLength(0);
  expect(announced()).toEqual(["saved"]);
});

test("read approvals survive eviction by errors, rehydration and a fresh client until explicit clear", async () => {
  const first = await mount();
  const old = pending("schedule-p-daily-1000");
  await first.wire.snapshot(old);
  store().markAllRead();
  store().pushBatch(
    Array.from({ length: NOTICE_LIMIT }, (_, i) => ({
      key: `error:${i}`,
      kind: "error",
      title: "오류",
      body: "",
    })),
  );
  store().markAllRead();
  expect(store().items.every((item) => item.kind === "error")).toBe(true);
  await act(async () => first.wire.resync());
  await first.wire.snapshot(old);
  expect(announced()).toEqual([old.id]);
  first.unmount();
  await useNotifications.persist.rehydrate();
  const next = await mount();
  await next.wire.snapshot(old);
  act(() => next.wire.emit(old));
  expect(announced()).toEqual([old.id]);
  expect(store().unread).toBe(0);
  const later = pending("schedule-p-daily-2000");
  act(() => next.wire.emit(later));
  expect(announced()).toEqual([old.id, later.id]);
  expect(store().unread).toBe(1);
  store().clear();
  await act(async () => next.wire.resync());
  await next.wire.snapshot(later);
  expect(announced()).toEqual([old.id, later.id]);
  next.unmount();
  await useNotifications.persist.rehydrate();
  const fresh = await mount();
  await fresh.wire.snapshot(later);
  expect(announced()).toEqual([old.id, later.id, later.id]);
});

test.each(["method_not_found", "internal", null])(
  "old resync cannot refresh without a new ACK (error=%s)",
  async (error) => {
    const { wire } = await mount();
    const send = wire.send.bind(wire);
    const spy = vi.spyOn(wire, "send").mockImplementation((frame) => {
      const msg = JSON.parse(new TextDecoder().decode(decodeFrame(frame).body));
      if (msg.type === "hello") {
        wire.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId: "two" });
      } else if (msg.type === "subscribe") {
        wire.sent.push(msg);
        if (error && msg.topic === "notify.raised")
          queueMicrotask(() => wire.deliver({ type: "response", id: msg.id, error: { code: error } }));
        else wire.deliver({ type: "subscribed", id: msg.id, subId: msg.id, rev: "1" });
      } else send(frame);
    });
    await act(async () => {
      wire.resync();
      wire.close();
      wire.connect();
    });
    expect(wire.client.state).toBe("ready");
    spy.mockRestore();
    expect(wire.client.diagnostics().subscriptions.rejected).toBe(error === "method_not_found" ? 1 : 0);
    expect(wire.requests(method)).toHaveLength(error ? 1 : 2);
    if (error === "internal") await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
    if (error !== "method_not_found") {
      await wire.snapshot(pending("recovered"));
      expect(announced()).toEqual(["recovered"]);
    }
  },
);

function evictRuns() {
  store().pushBatch(
    Array.from({ length: NOTICE_LIMIT }, (_, i) => ({
      key: `other:${i}`,
      kind: "error",
      title: "오류",
      body: "",
    })),
  );
  store().markAllRead();
  expect(store().items.every((item) => item.kind === "error")).toBe(true);
}
const approvals = (count: number) => Array.from({ length: count }, (_, i) => pending(`schedule-p-job${i}-1000`));

test.each([100, 101, 200, 2048])(
  "keeps %i unresolved approvals across eviction, restarts and a single new episode",
  async (n) => {
    const batch = approvals(n);
    const first = await mount();
    await first.wire.snapshot(...batch);
    expect(announced()).toEqual(batch.map((item) => item.id));
    expect(store().items).toHaveLength(NOTICE_LIMIT);
    expect(store().unread).toBe(NOTICE_LIMIT);
    store().markAllRead();
    act(() => first.wire.emit(pending("unrelated")));
    evictRuns();
    first.unmount();
    vi.clearAllMocks();

    for (const change of [false, true, false]) {
      await useNotifications.persist.rehydrate();
      const { wire, unmount } = await mount();
      const next = pending("schedule-p-job0-2000");
      if (change) batch[0] = next;
      await wire.snapshot(...batch);
      expect(announced()).toEqual(change ? [next.id] : []);
      expect(store().unread).toBe(change ? 1 : 0);
      const saved = JSON.parse(localStorage.getItem("devbox.notifications")!).state;
      expect(saved.pendingScheduleIds).toEqual(batch.map((item) => item.id));
      evictRuns();
      unmount();
      vi.clearAllMocks();
    }
  },
);

test("a snapshot keeps newer live deliveries, drops resolved IDs and cannot undo clear in this session", async () => {
  const batch = approvals(200);
  const { wire, unmount } = await mount();
  const latest = pending("during-query");
  act(() => wire.emit(latest));
  await wire.snapshot(...batch);
  const saved = () => JSON.parse(localStorage.getItem("devbox.notifications")!).state.pendingScheduleIds;
  expect(saved()).toContain(latest.id);
  evictRuns();
  expect(localStorage.getItem("devbox.notifications")).not.toContain("검사");
  await act(async () => wire.resync());
  await wire.snapshot(latest);
  expect(saved()).toEqual([latest.id]);
  store().clear();
  await act(async () => wire.resync());
  await wire.snapshot(latest);
  expect(saved()).toEqual([]);
  expect(announced()).toHaveLength(201);
  unmount();
  await useNotifications.persist.rehydrate();
  const fresh = await mount();
  await fresh.wire.snapshot(latest);
  expect(announced().slice(201)).toEqual([latest.id]);
});

test("live approvals survive restart before the first snapshot returns", async () => {
  const batch = approvals(200);
  const first = await mount();
  act(() => {
    for (const event of batch) first.wire.emit(event);
  });
  expect(announced()).toEqual(batch.map((event) => event.id));
  evictRuns();
  first.unmount();
  await useNotifications.persist.rehydrate();
  const { wire } = await mount();
  await wire.snapshot(...batch);
  expect(announced()).toHaveLength(batch.length);
  expect(store().unread).toBe(0);
});

test("a superseded or failed response cannot discard pending approval IDs", async () => {
  const batch = approvals(200);
  const { wire } = await mount();
  await wire.snapshot(...batch);
  evictRuns();
  await act(async () => wire.resync());
  await act(async () => wire.resync());
  await wire.snapshot();
  await act(async () => wire.fail(method));
  expect(JSON.parse(localStorage.getItem("devbox.notifications")!).state.pendingScheduleIds).toEqual(
    batch.map((item) => item.id),
  );
});

test("a clear during refresh keeps old approvals dismissed for this session only", async () => {
  const batch = approvals(200);
  const first = await mount();
  await first.wire.snapshot(...batch);
  evictRuns();
  first.unmount();
  vi.clearAllMocks();
  await useNotifications.persist.rehydrate();
  const { wire, unmount } = await mount();
  store().clear();
  const next = pending("schedule-p-job201-2000");
  await wire.snapshot(...batch, next);
  expect(announced()).toEqual([next.id]);
  expect(store().pendingScheduleIds).toEqual([next.id]);
  unmount();
  await useNotifications.persist.rehydrate();
  const fresh = await mount();
  await fresh.wire.snapshot(...batch, next);
  expect(announced().slice(1)).toEqual(batch.map((item) => item.id));
});

test.each(["temporarily missing", "new after a full list"])(
  "restores all seen approvals when they return in a current snapshot (%s)",
  async (scenario) => {
    const { wire, unmount } = await mount();
    const active = approvals(101);
    if (scenario === "temporarily missing") {
      await wire.snapshot(...active);
      await act(async () => wire.resync());
      await wire.snapshot();
      expect(store().pendingScheduleIds).toEqual([]);
      await act(async () => wire.resync());
    } else {
      await wire.snapshot(...Array.from({ length: 2048 }, (_, i) => pending(`schedule-p-job${i}-500`)));
      vi.clearAllMocks();
      await act(async () => wire.resync());
      act(() => {
        for (const item of active) wire.emit(item);
      });
    }
    await wire.snapshot(...active);
    expect(announced()).toEqual(active.map(({ id }) => id));
    evictRuns();
    unmount();
    await useNotifications.persist.rehydrate();
    const next = await mount();
    await next.wire.snapshot(...active);
    expect(announced().slice(active.length)).toEqual([]);
    expect(store().pendingScheduleIds).toEqual(active.map(({ id }) => id));
  },
);

test("a one-ID overflow stays in recent receipts without growing the pending list", async () => {
  const active = approvals(2049);
  const first = await mount();
  await first.wire.snapshot(...active);
  expect(announced()).toHaveLength(active.length);
  expect(store().pendingScheduleIds).toHaveLength(2048);
  expect(store().scheduleReceipts).toHaveLength(NOTICE_LIMIT);
  evictRuns();
  first.unmount();
  await useNotifications.persist.rehydrate();
  const next = await mount();
  await next.wire.snapshot(...active);
  expect(announced().slice(active.length)).toEqual([]);
});

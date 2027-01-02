import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { bodyDrawn, openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { AgentDataProvider, useAgentData } from "../agents/AgentData";
import { chatTask, task } from "../agents/test-fixtures";
import { ProjectWire } from "../projects/test-wire";
import { AttentionBridge } from "./AttentionBridge";
import { nativeAttention } from "./native";
import { useNotifications } from "./store";

vi.mock("./native", () => ({ nativeAttention: vi.fn(), nativeBadge: vi.fn() }));
afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  vi.clearAllMocks();
});

const message = "승인 대기";
function Revision() {
  return <span>{useAgentData().list.data?.rev}</span>;
}
async function mount(chat = false) {
  const wire = new ProjectWire();
  const make = (id: string, state: "waiting" | "idle") => (chat ? chatTask(id, state) : task(id, state));
  const view = render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <Revision />
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  let revision = 1;
  async function snapshot(atMs?: number, title = "작업 a", seq?: number, state: "waiting" | "idle" = "waiting") {
    const rev = String(++revision);
    const item =
      atMs === undefined
        ? chat
          ? chatTask("a")
          : task("a")
        : {
            ...make("a", state),
            title,
            attention: { kind: state === "waiting" ? "input" : "idle", atMs, message, seq },
          };
    await act(async () => wire.reply("agents.list", { rev, items: [item] }));
    await screen.findByText(rev);
  }
  async function reconnect(atMs: number, seq?: number, state?: "waiting" | "idle") {
    const requests = wire.requests("agents.list").length;
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await waitFor(() => expect(wire.requests("agents.list").length).toBeGreaterThan(requests));
    await snapshot(atMs, "작업 a", seq, state);
  }
  async function event(atMs?: number, seq?: number, state = "waiting", id = "a", kind?: string) {
    const sub = wire.sent.filter((m) => m.topic === "agents.attention").at(-1)!;
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: String(++revision),
        payload: { id, state, message, atMs, seq, kind },
      }),
    );
  }
  async function batch(tasks: { id: string; atMs: number }[]) {
    const rev = String(++revision);
    const items = tasks.map(({ id, atMs }) => ({
      ...task(id, "waiting"),
      attention: { kind: "input", message, atMs, seq: 1 },
    }));
    await act(async () => wire.reply("agents.list", { rev, items }));
    await screen.findByText(rev);
  }
  return { view, snapshot, reconnect, event, batch, wire };
}

test("the tail of a full read history cannot be replayed by a push earlier in the same batch", async () => {
  const store = useNotifications.getState();
  store.push({ key: "agent:z", id: "z", kind: "agent", title: "z", body: message, attention: { atMs: 3000, seq: 1 } });
  for (let i = 0; i < 99; i++) store.push({ key: `e${i}`, kind: "error", title: "err", body: "" });
  store.markAllRead();
  const { batch, view } = await mount();
  const tasks = [
    { id: "a", atMs: 2000 },
    { id: "z", atMs: 3000 },
  ];
  await batch(tasks);
  expect(
    useNotifications
      .getState()
      .items.filter((n) => !n.read)
      .map((n) => n.key),
  ).toEqual(["agent:a"]);
  store.markAllRead();
  view.unmount();
  await useNotifications.persist.rehydrate();
  const next = await mount();
  await next.batch(tasks);
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).not.toHaveBeenCalled();
});

test("101 waits restore the newest 100 once, even on a fresh client", async () => {
  const tasks = Array.from({ length: 101 }, (_, i) => ({ id: String(i).padStart(3, "0"), atMs: 1000 - i }));
  const a = await mount();
  const changed = vi.fn();
  const off = useNotifications.subscribe(changed);
  try {
    await a.batch(tasks);
    expect(useNotifications.getState().items.map((n) => n.id)).toEqual(tasks.slice(0, 100).map((t) => t.id));
    expect(changed).toHaveBeenCalledTimes(1);
  } finally {
    off();
  }
  useNotifications.getState().markAllRead();
  a.view.unmount();
  await useNotifications.persist.rehydrate();
  const b = await mount();
  await b.batch(tasks);
  expect(useNotifications.getState().unread).toBe(0);
});

test.each([1000, 61000])("a new identical wait after %i ms is unread on reconnect, exactly once", async (delay) => {
  const { snapshot, reconnect, event } = await mount();
  const first = Date.now() - 3000;
  await snapshot();
  await event(first);
  expect(useNotifications.getState().unread).toBe(1);
  useNotifications.getState().markAllRead();
  await reconnect(first + delay);
  expect(useNotifications.getState().unread).toBe(1);
  expect(useNotifications.getState().items).toHaveLength(1);
  expect(useNotifications.getState().items[0]).toMatchObject({ attention: { atMs: first + delay } });
  useNotifications.getState().markAllRead();
  await reconnect(first + delay);
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
});

test("equal or older live and list replays never replace a newer read notice, including after clear", async () => {
  const { snapshot, reconnect, event } = await mount();
  await snapshot();
  await event(7000);
  useNotifications.getState().markAllRead();
  const read = useNotifications.getState().items;
  await event(7000);
  await event(6000);
  await reconnect(6000);
  expect(useNotifications.getState().items).toEqual(read);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  useNotifications.getState().clear();
  await reconnect(7000);
  await event(7000);
  expect(useNotifications.getState().items).toHaveLength(0);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
});

test("a hydrated notice survives title changes and a fresh client, but a later occurrence is new", async () => {
  const a = await mount();
  await a.snapshot(1200, "변경 전");
  useNotifications.getState().markAllRead();
  a.view.unmount();
  await useNotifications.persist.rehydrate();
  const b = await mount();
  await b.snapshot(1200);
  expect(useNotifications.getState().unread).toBe(0);
  await b.reconnect(1300);
  expect(useNotifications.getState().unread).toBe(1);
  expect(nativeAttention).not.toHaveBeenCalled();
});

test.each(["unread", "read", "cleared"])(
  "delayed live after an %s snapshot never recreates the item",
  async (state) => {
    const { snapshot, event, reconnect } = await mount();
    await snapshot(7000);
    if (state === "read") useNotifications.getState().markAllRead();
    if (state === "cleared") useNotifications.getState().clear();
    const items = useNotifications.getState().items;
    await event(6000);
    await reconnect(7000);
    await event(7000);
    await event(7000);
    expect(nativeAttention).toHaveBeenCalledTimes(state === "unread" ? 1 : 0);
    expect(useNotifications.getState().items).toBe(items);
  },
);

test.each([7000, 6500])("task order survives equal or decreasing clock readings at %i ms", async (later) => {
  const { snapshot, event, view } = await mount();
  await snapshot();
  await event(7000, 2);
  useNotifications.getState().markAllRead();
  await event(later, 3, "failed");
  expect(useNotifications.getState().unread).toBe(1);
  expect(useNotifications.getState().items[0]?.title).toContain("실패");
  expect(nativeAttention).toHaveBeenCalledTimes(2);
  useNotifications.getState().markAllRead();
  view.unmount();
  await useNotifications.persist.rehydrate();
  const b = await mount();
  await b.snapshot(7000, "작업 a", 2);
  await b.event(later, 3, "failed");
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(2);
});

test("a legacy live event uses receipt time only until the first matching snapshot", async () => {
  const { snapshot, event, reconnect } = await mount();
  await snapshot();
  const time = Date.now() - 10;
  await event();
  useNotifications.getState().markAllRead();
  await reconnect(time);
  expect(useNotifications.getState().unread).toBe(0);
  await reconnect(time + 1);
  expect(useNotifications.getState().unread).toBe(1);
});

test.each([
  { prior: "stored", match: "live", next: "live", atMs: 7000 },
  { prior: "evicted", match: "snapshot", next: "live", atMs: 6500 },
  { prior: "live", match: "snapshot", next: "snapshot", atMs: 7000 },
  { prior: "snapshot", match: "live", next: "snapshot", atMs: 6500 },
])("legacy order follows the first timestamp match in memory only %j", async ({ prior, match, next, atMs }) => {
  const get = useNotifications.getState;
  if (prior === "stored" || prior === "evicted") {
    get().push({ key: "agent:a", kind: "agent", title: "작업 a", body: message, attention: { atMs: 7000 } });
    if (prior === "evicted") {
      get().pushBatch(
        Array.from({ length: 100 }, (_, i) => ({ key: `e${i}`, kind: "error", title: "오류", body: "" })),
      );
    }
    get().markAllRead();
    await useNotifications.persist.rehydrate();
  }
  const { snapshot, event, reconnect } = await mount();
  if (prior === "live") await event(7000);
  if (prior === "snapshot") await snapshot(7000);
  get().markAllRead();
  vi.mocked(nativeAttention).mockClear();
  const saved = localStorage.getItem("devbox.notifications");
  if (match === "live") await event(7000, 7);
  else await snapshot(7000, "작업 a", 7);
  expect(localStorage.getItem("devbox.notifications")).toBe(saved);
  expect(get().unread).toBe(0);
  expect(nativeAttention).not.toHaveBeenCalled();

  if (next === "live") await event(atMs, 8, "idle");
  else await reconnect(atMs, 8, "idle");
  expect(get().unread).toBe(1);
  expect(get().items[0]).toMatchObject({ key: "agent:a", attention: { atMs, seq: 8 } });
  expect(get().items[0]?.title).toContain("다음 지시 대기");
  await event(atMs, 8, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  get().markAllRead();
  await event(7000, 7);
  await event(6900);
  await event(7000);
  await reconnect(7000);
  await event(atMs, 8, "idle");
  expect(get().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
});

test.each(["unread", "read", "cleared"])("legacy order preserves the delayed live prompt when %s", async (state) => {
  const { snapshot, event, reconnect } = await mount();
  await snapshot(7000);
  if (state === "read") useNotifications.getState().markAllRead();
  if (state === "cleared") useNotifications.getState().clear();
  const before = useNotifications.getState().items;
  await reconnect(7000, 7);
  await reconnect(8000, 6);
  await event(8000, 6);
  expect(nativeAttention).not.toHaveBeenCalled();
  await event(7000, 7);
  await event(7000, 7);
  expect(useNotifications.getState().items).toBe(before);
  expect(nativeAttention).toHaveBeenCalledTimes(state === "unread" ? 1 : 0);
  await event(6500, 8, "idle");
  expect(useNotifications.getState().items[0]?.attention).toEqual({ atMs: 6500, seq: 8 });
  expect(nativeAttention).toHaveBeenCalledTimes(state === "unread" ? 2 : 1);
});

test("legacy order ignores older and invalid sequence hints and stays local to the task and client", async () => {
  const { event, view } = await mount();
  await event(7000);
  useNotifications.getState().markAllRead();
  await event(6500, 100);
  await event(7000, -1);
  await event(7000, Number.MAX_SAFE_INTEGER + 1);
  await event(7000, 7);
  await event(7000, 6);
  await event(7000, 7);
  expect(useNotifications.getState().unread).toBe(0);
  await event(6500, 1, "idle", "b");
  expect(useNotifications.getState().items[0]?.key).toBe("agent:b");
  await event(6500, 8, "idle");
  expect(useNotifications.getState().unread).toBe(2);
  useNotifications.getState().clear();
  await event(7000, 7);
  expect(useNotifications.getState().items).toHaveLength(0);
  await event(7100);
  expect(useNotifications.getState().items[0]?.attention).toEqual({ atMs: 7100 });
  useNotifications.getState().clear();
  view.unmount();
  const fresh = await mount();
  await fresh.event(7000, 7);
  expect(useNotifications.getState().unread).toBe(1);
});

test("legacy order rejects an old live wait before the same-time completion is announced", async () => {
  const { snapshot, event, reconnect } = await mount();
  await snapshot(7000);
  await reconnect(7000, 7);
  await event(7000);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  await reconnect(7000, 8, "idle");
  await event(7000);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  await event(7000, 8, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(2);
  expect(vi.mocked(nativeAttention).mock.lastCall?.[0].title).toContain("다음 지시 대기");
});

test.each([
  { repeated: false, liveSeq: undefined, replay: "live", state: "read" },
  { repeated: false, liveSeq: undefined, replay: "snapshot", state: "cleared" },
  { repeated: true, liveSeq: undefined, replay: "live", state: "unread" },
  { repeated: true, liveSeq: 7, replay: "snapshot", state: "unread" },
])(
  "legacy order remembers a time-only match after a numbered snapshot %j",
  async ({ repeated, liveSeq, replay, state }) => {
    const { snapshot, event, reconnect } = await mount();
    const get = useNotifications.getState;
    await snapshot(7000, "작업 a", 7);
    const first = get().items;
    if (repeated) {
      await reconnect(7000);
      await reconnect(7000);
    }
    await event(7000, liveSeq);
    await event(7000, liveSeq);
    expect(nativeAttention).toHaveBeenCalledTimes(1);
    expect(get().items).toBe(first);

    await reconnect(6500, 8, "idle");
    expect(get().items[0]?.attention).toEqual({ atMs: 6500, seq: 8 });
    if (state === "read") get().markAllRead();
    if (state === "cleared") get().clear();
    const beforeReplay = get().items;
    if (replay === "live") await event(7000);
    else await reconnect(7000);
    expect(get().items).toBe(beforeReplay);
    expect(nativeAttention).toHaveBeenCalledTimes(1);
    await event(6500, 8, "idle");
    expect(nativeAttention).toHaveBeenCalledTimes(state === "unread" ? 2 : 1);
    expect(get().unread).toBe(state === "unread" ? 1 : 0);
  },
);

test.each(["live", "snapshot"])("legacy order cannot move behind a known sequence on %s", async (source) => {
  const { snapshot, event } = await mount();
  await event(7000, 7);
  await event(7100);
  expect(useNotifications.getState().items[0]?.attention).toEqual({ atMs: 7100 });
  useNotifications.getState().markAllRead();
  if (source === "live") await event(7100, 6);
  else await snapshot(7100, "작업 a", 6);
  await event(7000, 7);
  await event(7100, 8);
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(2);
  await event(6900, 9, "idle");
  expect(useNotifications.getState().items[0]?.attention).toEqual({ atMs: 6900, seq: 9 });
  expect(nativeAttention).toHaveBeenCalledTimes(3);
});

test("identical idle turns in one millisecond are distinct by sequence and never replay", async () => {
  const { snapshot, event } = await mount();
  await snapshot();
  await event(7000, 1, "idle");
  useNotifications.getState().markAllRead();
  await event(7000, 2, "idle");
  expect(useNotifications.getState().unread).toBe(1);
  expect(useNotifications.getState().items[0]?.attention).toEqual({ atMs: 7000, seq: 2 });
  useNotifications.getState().markAllRead();
  await event(7000, 2, "idle");
  await event(7000, 1, "idle");
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(2);
});

test.each([true, false])("a popout retry respects a newer evicted receipt with sequence %s", async (ordered) => {
  const stamp = (n: number) => (ordered ? { seq: n, atMs: 7000 } : { atMs: 7000 + n });
  const key = "agent:a";
  const store = useNotifications.getState();
  store.push({ key, kind: "agent", title: "완료", body: message, attention: stamp(1) });
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
  store.markAllRead();
  const items = Array.from({ length: 100 }, (_, i) => ({
    key: `error:${i}`,
    kind: "error",
    title: "오류",
    body: "",
    atMs: 1000,
    read: true,
  }));
  const state = { items, receipts: [{ key, attention: stamp(2) }] };
  localStorage.setItem("devbox.notifications", JSON.stringify({ state, version: 0 }));
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  store.markAllRead();
  await useNotifications.persist.rehydrate();
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(items.map((item) => item.key));
  expect(useNotifications.getState().receipts).toEqual(state.receipts);

  const { event, snapshot } = await mount();
  await snapshot(stamp(2).atMs, "작업 a", stamp(2).seq);
  await event(stamp(2).atMs, stamp(2).seq);
  expect(nativeAttention).not.toHaveBeenCalled();
  expect(useNotifications.getState().unread).toBe(0);
  await event(stamp(3).atMs, stamp(3).seq);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  expect(useNotifications.getState().unread).toBe(1);
});

test("a_chat_notice_missed_while_away_is_told_once", async () => {
  const { snapshot, reconnect, event } = await mount(true);
  await snapshot();
  await reconnect(7000, 3, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  expect(vi.mocked(nativeAttention).mock.lastCall?.[0]).toEqual({
    id: "a",
    title: "작업 a · 다음 지시 대기",
    body: "claude — 승인 대기",
    visible: false,
  });
  await event(7000, 3, "idle");
  await reconnect(7000, 3, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  expect(useNotifications.getState().items).toHaveLength(1);
});

test("a CLI completion stays read when the restarted daemon lists it and the event arrives again", async () => {
  const { snapshot, event, reconnect, wire } = await mount();
  await snapshot();
  await event(7000, 3, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  expect(useNotifications.getState().unread).toBe(1);
  useNotifications.getState().markAllRead();
  const read = useNotifications.getState().items;
  const deliver = wire.deliver.bind(wire);
  vi.spyOn(wire, "deliver").mockImplementationOnce((msg) => {
    expect(msg).toMatchObject({ type: "welcome" });
    deliver({ ...(msg as object), daemonId: "restarted" });
  });
  await reconnect(7000, 3, "idle");
  await event(7000, 3, "idle");
  expect(useNotifications.getState().items).toEqual(read);
  expect(useNotifications.getState().unread).toBe(0);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
  await event(7000, 4, "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(2);
  expect(useNotifications.getState().unread).toBe(1);
});

test("a_cli_task_stays_quiet_after_a_reconnection", async () => {
  const { snapshot, reconnect } = await mount();
  await snapshot();
  await reconnect(7000, 3);
  expect(nativeAttention).not.toHaveBeenCalled();
  expect(useNotifications.getState().unread).toBe(1);
});

test("the_first_connection_stays_quiet", async () => {
  const { snapshot } = await mount(true);
  await snapshot(7000, "작업 a", 3);
  expect(nativeAttention).not.toHaveBeenCalled();
  expect(useNotifications.getState().unread).toBe(1);
});

test("a_notice_already_told_is_not_told_again", async () => {
  const { snapshot, reconnect, event } = await mount(true);
  await snapshot();
  await event(7000, 3);
  await reconnect(7000, 3);
  expect(nativeAttention).toHaveBeenCalledTimes(1);
});

test("a_chat_on_screen_is_marked_visible", async () => {
  resetWorkbench();
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const drawn = bodyDrawn();
  try {
    void openTarget({ kind: "agent", id: "a" });
    const { snapshot, reconnect } = await mount(true);
    await snapshot();
    await reconnect(7000, 3);
    expect(vi.mocked(nativeAttention).mock.lastCall?.[0].visible).toBe(true);
  } finally {
    drawn();
    resetWorkbench();
    vi.restoreAllMocks();
  }
});

test("a resting conversation's missed notice waits out the snooze", async () => {
  const { snapshot, reconnect, event } = await mount(true);
  await snapshot();
  useNotifications.setState({ idleSnoozeUntilMs: Date.now() + 60_000 });
  await reconnect(7000, 3, "idle");
  useNotifications.setState({ idleSnoozeUntilMs: 0 });
  await event(7000, 3, "idle");
  expect(nativeAttention).not.toHaveBeenCalled();
});

test("idle do-not-disturb does not silence an idle task's failure or a folder confirmation", async () => {
  const { snapshot, event } = await mount(true);
  await snapshot();
  useNotifications.setState({ idleSnoozeUntilMs: Date.now() + 60000 });
  try {
    await event(8000, 4, "idle", "a", "failed");
    await event(9000, 5, "idle", "a", "input");
    expect(nativeAttention).toHaveBeenCalledTimes(2);
    expect(nativeAttention).toHaveBeenLastCalledWith(
      expect.objectContaining({ title: expect.stringContaining("입력 대기") }),
    );
  } finally {
    useNotifications.setState({ idleSnoozeUntilMs: 0 });
  }
});

test("a terminal prompt observation never raises a completion notification", async () => {
  const { snapshot, event } = await mount();
  await snapshot();
  await event(7100, 1, "idle", "a", "standby");
  await event(7200, 2, "idle", "a", "estimatedIdle");
  expect(useNotifications.getState().items).toHaveLength(0);
  expect(nativeAttention).not.toHaveBeenCalled();
  await event(7300, 3, "idle", "a", "idle");
  expect(nativeAttention).toHaveBeenCalledTimes(1);
});

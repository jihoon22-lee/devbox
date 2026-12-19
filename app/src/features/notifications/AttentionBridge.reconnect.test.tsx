import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { AgentDataProvider, useAgentData } from "../agents/AgentData";
import { task } from "../agents/test-fixtures";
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
async function mount() {
  const wire = new ProjectWire();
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
  async function snapshot(atMs?: number, title = "작업 a", seq?: number) {
    const rev = String(++revision);
    const item =
      atMs === undefined
        ? task("a")
        : {
            ...task("a", "waiting"),
            title,
            attention: { kind: "input", atMs, message, seq },
          };
    await act(async () => wire.reply("agents.list", { rev, items: [item] }));
    await screen.findByText(rev);
  }
  async function reconnect(atMs: number) {
    const requests = wire.requests("agents.list").length;
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await waitFor(() => expect(wire.requests("agents.list").length).toBeGreaterThan(requests));
    await snapshot(atMs);
  }
  async function event(atMs?: number, seq?: number, state = "waiting") {
    const sub = wire.sent.filter((m) => m.topic === "agents.attention").at(-1)!;
    await act(async () =>
      wire.deliver({
        type: "event",
        subId: sub.id,
        rev: String(++revision),
        payload: { id: "a", state, message, atMs, seq },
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
  return { view, snapshot, reconnect, event, batch };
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

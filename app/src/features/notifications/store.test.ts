import { useToasts } from "../../ui/Toast";
import { useNotifications } from "./store";

beforeEach(() => useNotifications.getState().clear());
afterEach(() => useToasts.getState().items.forEach((item) => useToasts.getState().dismiss(item.id)));
test("replacement moves the same agent first and resets unread", () => {
  const n = useNotifications.getState();
  n.push({ key: "agent:a", id: "a", kind: "agent", title: "입력 대기", body: "needs Bash" });
  n.push({ key: "agent:b", kind: "agent", title: "다른 작업", body: "" });
  n.markAllRead();
  n.push({ key: "agent:a", kind: "agent", title: "다음 지시 대기", body: "done" });
  expect(useNotifications.getState().items.map((x) => x.key)).toEqual(["agent:a", "agent:b"]);
  expect(useNotifications.getState().unread).toBe(1);
  n.markRead("agent:a");
  expect(useNotifications.getState().unread).toBe(0);
});
test("retains the latest 100 items and derives unread", () => {
  for (let i = 0; i < 120; i++)
    useNotifications.getState().push({ key: `e${i}`, kind: "error", title: `${i}`, body: "" });
  expect(useNotifications.getState().items).toHaveLength(100);
  expect(useNotifications.getState().items[0]?.key).toBe("e119");
  expect(useNotifications.getState().unread).toBe(100);
  useNotifications.getState().clear();
  expect(useNotifications.getState().unread).toBe(0);
});
test("recent agent receipts keep only bounded identity fields and clear with history", async () => {
  const store = useNotifications.getState();
  for (let i = 0; i < 102; i++)
    store.push({
      key: `agent:${i}`,
      kind: "agent",
      title: "작업",
      body: "알림",
      attention: { atMs: i, seq: 1 },
    });
  for (let i = 0; i < 100; i++) store.pushOnce({ key: `run:${i}`, kind: "run", title: "", body: "" });
  await useNotifications.persist.rehydrate();
  const raw = () => JSON.parse(localStorage.getItem("devbox.notifications")!).state;
  expect(raw().receipts).toHaveLength(100);
  expect(raw().receipts[0]).toEqual({ key: "agent:101", attention: { atMs: 101, seq: 1 } });
  expect(raw().receipts.at(-1).key).toBe("agent:2");
  store.clear();
  expect(raw().receipts).toEqual([]);
});

test("hydration validates items, bounds history and refuses unsafe targets", async () => {
  const valid = { key: "a", kind: "agent", title: "작업", body: "", atMs: 1, read: false };
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({
      state: {
        unread: 999,
        items: [
          { ...valid, target: { to: "https://evil.test", search: { id: "a" } } },
          { ...valid, key: "b", target: { to: "/agents", search: { id: "b", gateway: "ws://evil.test" } } },
          { ...valid },
          { ...valid, key: "bad", atMs: "now" },
          { ...valid, key: "bad2", read: "yes" },
        ],
      },
      version: 0,
    }),
  );
  await useNotifications.persist.rehydrate();
  const state = useNotifications.getState();
  expect(state.items.map((x) => x.key)).toEqual(["a", "b"]);
  expect(state.items[0]?.target).toBeUndefined();
  expect(state.items[1]?.target).toEqual({ to: "/agents", search: { id: "b" } });
  expect(state.unread).toBe(2);
  expect(typeof state.push).toBe("function");
});
test("denied storage keeps memory usable; danger toast persists after expiry", async () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("denied");
  });
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("denied");
  });
  await useNotifications.persist.rehydrate();
  vi.useFakeTimers();
  try {
    useToasts.getState().push({ tone: "danger", title: "실패", body: "이유" });
    useToasts.getState().push({ tone: "warn", title: "경고" });
    vi.advanceTimersByTime(5000);
    expect(useToasts.getState().items).toHaveLength(0);
    expect(useNotifications.getState().items).toHaveLength(1);
    expect(useNotifications.getState().items[0]).toMatchObject({ kind: "error", title: "실패", body: "이유" });
  } finally {
    vi.useRealTimers();
  }
});

test("a stale popout write preserves main notices and storage events refresh memory", () => {
  const n = useNotifications.getState();
  n.push({ key: "old", kind: "error", title: "old", body: "" });
  const stale = useNotifications.getState().items;
  n.push({ key: "main", kind: "agent", title: "main", body: "" });
  const latest = localStorage.getItem("devbox.notifications")!;
  useNotifications.setState({ items: stale, unread: 1 });
  localStorage.setItem("devbox.notifications", latest);
  n.push({ key: "popout", kind: "error", title: "popout", body: "" });
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(["popout", "main", "old"]);
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({
      state: { items: [{ key: "other", kind: "agent", title: "other", body: "", atMs: 1, read: true }] },
      version: 0,
    }),
  );
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(["other"]);
  expect(useNotifications.getState().unread).toBe(0);
});

test("denied writes with readable old storage preserve successive memory notices", () => {
  const n = useNotifications.getState();
  n.push({ key: "old", kind: "error", title: "old", body: "" });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  n.push({ key: "one", kind: "error", title: "one", body: "" });
  n.push({ key: "two", kind: "error", title: "two", body: "" });
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(["two", "one", "old"]);
});
test("run event identity survives hydration and replay preserves read time and target", async () => {
  const notice = {
    key: "run:event-1",
    kind: "run" as const,
    title: "예약 실행 실패",
    body: "검사/test",
    target: { to: "/runs" as const, search: { projectId: "프로젝트/1", task: "검사/test", gateway: "ws://evil" } },
  };
  expect(useNotifications.getState().pushOnce(notice)).toBe(true);
  useNotifications.getState().markAllRead();
  const old = useNotifications.getState().items[0];
  await useNotifications.persist.rehydrate();
  expect(useNotifications.getState().pushOnce(notice)).toBe(false);
  expect(useNotifications.getState().items[0]).toEqual(old);
  expect(old?.target).toEqual({ to: "/runs", search: { projectId: "프로젝트/1", task: "검사/test" } });
  expect(useNotifications.getState().unread).toBe(0);
  expect(useNotifications.getState().pushOnce({ ...notice, key: "run:event-2" })).toBe(true);
  expect(useNotifications.getState().items).toHaveLength(2);
});

test("legacy approval history migrates without retaining failures, titles, tasks or targets in receipts", async () => {
  const id = "schedule-p-daily-1000";
  const item = {
    key: `run:${id}`,
    id,
    kind: "run",
    title: "예약 실행 승인 필요",
    body: "task-sensitive",
    target: { to: "/runs", search: { projectId: "p", task: "task-sensitive" } },
    atMs: 1,
    read: true,
  };
  const failure = { ...item, key: "run:schedule-p-daily-2000", id: "schedule-p-daily-2000", title: "예약 실행 실패" };
  const raw = () => JSON.parse(localStorage.getItem("devbox.notifications")!).state;
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({ state: { items: [item, failure], receipts: [] }, version: 0 }),
  );
  await useNotifications.persist.rehydrate();
  useNotifications.getState().pushBatch(
    Array.from({ length: 100 }, (_, i) => ({
      key: `error:${i}`,
      kind: "error",
      title: "오류",
      body: "",
    })),
  );
  expect(raw().scheduleReceipts).toEqual([id]);
  expect(JSON.stringify(raw())).not.toContain("task-sensitive");
  useNotifications.getState().clear();
  expect(raw().scheduleReceipts).toEqual([]);
});

test("schedule receipt hydration limits distinct IDs independently of agent receipts", async () => {
  const ids = Array.from({ length: 105 }, (_, i) => `schedule-p-daily-${i + 1}`);
  const scheduleReceipts = [null, {}, "", "   ", "x".repeat(300), "\0", ids[0], ...ids];
  const receipts = [{ key: "agent:one", attention: { atMs: 100, seq: 1 } }];
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({ state: { items: [], scheduleReceipts, receipts }, version: 0 }),
  );
  await useNotifications.persist.rehydrate();
  useNotifications.getState().markAllRead();
  const saved = JSON.parse(localStorage.getItem("devbox.notifications")!).state;
  expect(saved.scheduleReceipts).toEqual(ids.slice(0, 100));
  expect(saved.receipts).toEqual(receipts);
  const id = "schedule-p-later-1";
  const approval = { key: `run:${id}`, id, kind: "run" as const, title: "승인 필요", body: "", scheduleApproval: true };
  useNotifications.getState().pushOnce(approval);
  useNotifications.getState().markRead(approval.key);
  await useNotifications.persist.rehydrate();
  expect(useNotifications.getState().scheduleReceipts).toEqual([id, ...ids.slice(0, 99)]);
  expect(useNotifications.getState().items[0]).not.toHaveProperty("scheduleApproval");
  expect(useNotifications.getState().receipts).toEqual(receipts);
});

test("a second window sees schedule receipts when only the receipts changed", () => {
  const id = "schedule-p-daily-1000";
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({ state: { items: [], receipts: [], scheduleReceipts: [id] }, version: 0 }),
  );
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  expect(useNotifications.getState().scheduleReceipts).toEqual([id]);
  expect(
    useNotifications
      .getState()
      .pushOnce({ key: `run:${id}`, id, kind: "run", title: "", body: "", scheduleApproval: true }),
  ).toBe(false);
  expect(useNotifications.getState().items).toHaveLength(0);
});

const pendingHistory = () => JSON.parse(localStorage.getItem("devbox.notifications")!).state.pendingScheduleIds;
const scheduleApproval = (id: string) => ({
  key: `run:${id}`,
  id,
  kind: "run" as const,
  title: "예약 실행 승인 필요",
  body: "확인 필요",
  scheduleApproval: true,
});

test("pending approval IDs are validated and bounded separately from recent receipts", async () => {
  const ids = Array.from({ length: 2049 }, (_, i) => `schedule-p-job${i}-1000`);
  const pendingScheduleIds = ["", 7, "\0", "a".repeat(257), { command: "do not keep" }, ids[0], ...ids];
  localStorage.setItem(
    "devbox.notifications",
    JSON.stringify({ state: { items: [], receipts: [], pendingScheduleIds }, version: 0 }),
  );
  await useNotifications.persist.rehydrate();
  const store = useNotifications.getState();
  store.markAllRead();
  expect(pendingHistory()).toEqual(ids.slice(0, 2048));
  expect(store.pushOnce(scheduleApproval(ids[0]!))).toBe(false);
  expect(store.pushOnce(scheduleApproval(ids.at(-1)!))).toBe(true);
  expect(pendingHistory()).toEqual(ids.slice(0, 2048));
  store.clear();
  expect(pendingHistory()).toEqual([]);
});

test("a pending-only storage event and stale popout mutations keep the newest IDs", () => {
  const item = scheduleApproval("from-main");
  const remote = JSON.stringify({ state: { items: [], receipts: [], pendingScheduleIds: [item.id] }, version: 0 });
  localStorage.setItem("devbox.notifications", remote);
  const store = useNotifications.getState();
  store.snoozeIdle(500);
  expect(pendingHistory()).toEqual([item.id]);
  store.clearIdleSnooze();
  store.clear();
  localStorage.setItem("devbox.notifications", remote);
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  expect(useNotifications.getState()).toMatchObject({ pendingScheduleIds: [item.id] });
  store.push({ key: "error", kind: "error", title: "오류", body: "" });
  expect(store.pushOnce(item)).toBe(false);
  expect(pendingHistory()).toEqual([item.id]);
});

test("denied writes keep pending IDs in memory during rehydration, then retry on a later write", async () => {
  const store = useNotifications.getState();
  const denied = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  const approvals = Array.from({ length: 200 }, (_, i) => scheduleApproval(`schedule-p-job${i}-1000`));
  store.pushOnceBatch(approvals);
  await useNotifications.persist.rehydrate();
  expect(store.pushOnceBatch(approvals)).toEqual([]);
  denied.mockRestore();
  store.markAllRead();
  expect(pendingHistory()).toEqual(approvals.map(({ id }) => id));
});

test("an unreadable storage event cannot erase memory or write an empty history back", async () => {
  const item = scheduleApproval("already-delivered");
  const store = useNotifications.getState();
  store.pushOnce(item);
  const write = vi.spyOn(Storage.prototype, "setItem");
  const read = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw new Error("denied");
  });
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
  await useNotifications.persist.rehydrate();
  expect(write).not.toHaveBeenCalled();
  expect(useNotifications.getState().pendingScheduleIds).toEqual([item.id]);
  read.mockRestore();
  expect(pendingHistory()).toEqual([item.id]);
});

test("a current snapshot can retire only IDs known when its read started", () => {
  const store = useNotifications.getState();
  const old = scheduleApproval("resolved");
  const main = scheduleApproval("main");
  const other = scheduleApproval("other");
  store.pushOnce(old);
  const atStart = new Set(useNotifications.getState().pendingScheduleIds);
  const updated = { pendingScheduleIds: [old.id, other.id], items: [], receipts: [], scheduleReceipts: [] };
  localStorage.setItem("devbox.notifications", JSON.stringify({ state: updated, version: 0 }));
  expect(store.pushOnceBatch([main], { ids: [main.id], atStart })).toEqual([main]);
  expect(pendingHistory()).toEqual([main.id, other.id]);
  store.pushOnceBatch([], { ids: [], atStart: new Set(pendingHistory()) });
  expect(pendingHistory()).toEqual([]);
});

function failNextWrite() {
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
}

function setRemoteHistory(state: object) {
  localStorage.setItem("devbox.notifications", JSON.stringify({ state, version: 0 }));
  window.dispatchEvent(new StorageEvent("storage", { key: "devbox.notifications", storageArea: localStorage }));
}

test("a popout recovers an unsaved error without overwriting a main window approval or read mark", () => {
  const store = useNotifications.getState();
  const old = scheduleApproval("old");
  store.pushOnce(old);
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  const approval = scheduleApproval("main");
  setRemoteHistory({
    items: [
      { ...approval, atMs: Date.now(), read: false },
      { ...useNotifications.getState().items[1], read: true },
    ],
    receipts: [],
    scheduleReceipts: [approval.id, old.id],
    pendingScheduleIds: [approval.id],
  });
  store.push({ key: "second", kind: "error", title: "오류", body: "" });
  const saved = useNotifications.getState();
  expect(pendingHistory()).toEqual([approval.id]);
  expect(saved.items.find((item) => item.key === old.key)?.read).toBe(true);
  expect(saved.items.map((item) => item.key)).toEqual(expect.arrayContaining(["local", "second", approval.key]));
  expect(store.pushOnce(approval)).toBe(false);
});

test("another window clearing all notifications wins over stale unsaved history", () => {
  const store = useNotifications.getState();
  const old = scheduleApproval("before-clear");
  store.pushOnce(old);
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  const before = JSON.parse(localStorage.getItem("devbox.notifications")!).state;
  setRemoteHistory({
    items: [],
    receipts: [],
    scheduleReceipts: [],
    pendingScheduleIds: [],
    clearGeneration: (before.clearGeneration ?? 0) + 1,
  });
  store.push({ key: "new", kind: "error", title: "오류", body: "" });
  expect(pendingHistory()).toEqual([]);
  expect(useNotifications.getState().items.map((item) => item.key)).toEqual(["new"]);
});

test("merging a failed write never applies a read mark to a newer occurrence in the same millisecond", () => {
  vi.spyOn(Date, "now").mockReturnValue(1000);
  const store = useNotifications.getState();
  const item = { key: "agent:a", kind: "agent" as const, title: "대기", body: "", attention: { atMs: 900, seq: 1 } };
  store.push(item);
  store.markAllRead();
  failNextWrite();
  store.push({ ...item, attention: { atMs: 900, seq: 2 } });
  store.push({ key: "error", kind: "error", title: "오류", body: "" });
  expect(useNotifications.getState().items[1]).toMatchObject({ attention: { seq: 2 }, read: false });
});

const agent = { key: "agent:a", kind: "agent" as const, title: "완료", body: "" };
test.each([
  { local: { seq: 1, atMs: 900 }, remote: { seq: 2, atMs: 800 } },
  { local: { atMs: 800 }, remote: { atMs: 900 } },
  { local: { seq: 2, atMs: 800 }, remote: { seq: 2, atMs: 800 } },
])("a failed write preserves the read occurrence despite a reversed delivery clock %j", ({ local, remote }) => {
  vi.spyOn(Date, "now").mockReturnValue(1000);
  const store = useNotifications.getState();
  store.push({ ...agent, attention: local });
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  const newer = { ...agent, attention: remote, read: true, atMs: 950 };
  setRemoteHistory({ items: [newer] });
  store.markRead("local");
  const saved = useNotifications.getState();
  expect(saved.items.find((item) => item.key === agent.key)).toMatchObject({ attention: remote, read: true });
  expect(saved.receipts).toEqual([{ key: agent.key, attention: remote }]);
  expect(saved.unread).toBe(0);
});

test("a newer unsaved occurrence survives a remote read and a full receipt list", async () => {
  const store = useNotifications.getState();
  const newer = { seq: 2, atMs: 800 };
  const older = { seq: 1, atMs: 900 };
  const items = Array.from({ length: 100 }, (_, i) => ({ ...agent, key: `agent:${i}`, attention: older }));
  store.pushBatch(items);
  failNextWrite();
  store.push({ ...agent, attention: newer });
  setRemoteHistory({ items: [{ ...agent, attention: older, read: true, atMs: Date.now() + 1000 }] });
  store.clearIdleSnooze();
  await useNotifications.persist.rehydrate();
  const saved = useNotifications.getState();
  expect(saved.items.find((item) => item.key === agent.key)).toMatchObject({ attention: newer, read: false });
  expect(saved.receipts).toHaveLength(100);
  expect(saved.receipts.find((item) => item.key === agent.key)?.attention).toEqual(newer);
});

test("a full receipt list still compares evicted occurrences from both windows", async () => {
  const older = { seq: 1, atMs: 900 };
  const newer = { seq: 2, atMs: 800 };
  const receipts = Array.from({ length: 100 }, (_, i) => ({
    key: `agent:${i}`,
    attention: i === 0 ? newer : older,
  }));
  setRemoteHistory({ items: [], receipts });
  const store = useNotifications.getState();
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  setRemoteHistory({
    items: [],
    receipts: [
      { key: "agent:0", attention: older },
      { key: "agent:99", attention: newer },
    ],
  });
  store.markAllRead();
  await useNotifications.persist.rehydrate();
  const saved = useNotifications.getState().receipts;
  expect(saved).toHaveLength(100);
  for (const key of ["agent:0", "agent:99"])
    expect(saved.find((receipt) => receipt.key === key)?.attention).toEqual(newer);
});

test.each(["new", "renewed"])("a retry keeps a %s receipt at the front of a full history", async (change) => {
  const old = Array.from({ length: 100 }, (_, i) => ({
    key: i === 99 && change === "renewed" ? agent.key : `agent:${i}`,
    attention: { seq: 1, atMs: 900 },
  }));
  setRemoteHistory({ items: [], receipts: old });
  const store = useNotifications.getState();
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  const updated = { key: agent.key, attention: { seq: 2, atMs: 800 } };
  const remote = [updated, ...old.slice(0, 99)];
  setRemoteHistory({ items: [], receipts: remote });
  store.markRead("local");
  expect(useNotifications.getState().receipts).toEqual(remote);
  store.push({ ...agent, key: "agent:b", attention: { seq: 1, atMs: 700 } });
  await useNotifications.persist.rehydrate();
  expect(useNotifications.getState().receipts[1]).toEqual(updated);
});

test("a retry keeps unsaved work without reviving items evicted after a clock reversal", async () => {
  vi.spyOn(Date, "now").mockReturnValue(1000);
  const store = useNotifications.getState();
  const approval = scheduleApproval("already");
  const att = { seq: 1, atMs: 800 };
  store.pushOnce(approval);
  store.push({ ...agent, attention: att });
  failNextWrite();
  store.push({ key: "local", kind: "error", title: "오류", body: "" });
  const items = Array.from({ length: 100 }, (_, i) => ({
    key: `error:${i}`,
    kind: "error",
    title: "오류",
    body: "",
    atMs: 900,
    read: true,
  }));
  setRemoteHistory({ items, receipts: [{ key: agent.key, attention: att }], pendingScheduleIds: [approval.id] });
  store.markRead("local");
  await useNotifications.persist.rehydrate();
  const saved = useNotifications.getState();
  expect(saved.items.map((item) => item.key)).toEqual(["local", ...items.slice(0, 99).map((item) => item.key)]);
  expect(saved.unread).toBe(0);
  expect(saved.pendingScheduleIds).toEqual([approval.id]);
  expect(saved.receipts).toEqual([{ key: agent.key, attention: att }]);
});

test("a burst of unsaved errors cannot hide a later delivery from another window", async () => {
  vi.spyOn(Date, "now").mockReturnValue(1000);
  const store = useNotifications.getState();
  failNextWrite();
  store.pushBatch(
    Array.from({ length: 100 }, (_, i) => ({ key: `local:${i}`, kind: "error", title: "오류", body: "" })),
  );
  const remote = { ...agent, attention: { seq: 1, atMs: 900 }, atMs: 1100, read: false };
  setRemoteHistory({ items: [remote] });
  store.clearIdleSnooze();
  await useNotifications.persist.rehydrate();
  const saved = useNotifications.getState();
  expect(saved.items).toHaveLength(100);
  expect(saved.items[0]).toMatchObject(remote);
  expect(saved.items.at(-1)?.key).toBe("local:98");
});

test("a saved notice keeps the place of its request only when it is one", async () => {
  const valid = { kind: "agent", title: "작업", body: "", atMs: 1, read: false };
  const items = [3, 0, "3", -1, 1.5, null, 2 ** 60].map((request, at) => ({ ...valid, key: `agent:${at}`, request }));
  localStorage.setItem("devbox.notifications", JSON.stringify({ state: { items } }));
  await useNotifications.persist.rehydrate();
  const read = useNotifications.getState().items;
  expect(read.map((item) => item.request)).toEqual([3, 0, undefined, undefined, undefined, undefined, undefined]);
  expect("request" in read[2]!).toBe(false);
  useNotifications.getState().markRead("agent:0");
  expect(useNotifications.getState().items[0]).toMatchObject({ read: true, request: 3 });
});

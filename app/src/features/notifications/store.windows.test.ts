const key = "devbox.notifications";
const error = (n: string | number) => ({ key: `error:${n}`, kind: "error" as const, title: "오류", body: "" });
const agent = { key: "agent:a", kind: "agent" as const, attention: { seq: 2, atMs: 800 }, title: "완료", body: "" };
const approval = (id: string) => ({
  key: `run:${id}`,
  id,
  kind: "run" as const,
  title: "예약 실행 승인 필요",
  body: "확인 필요",
  scheduleApproval: true,
});
const run = approval("schedule-p-daily-1000");

// Each module has its own Zustand state and persistence callbacks. Deliver
// storage events by hand so multiple writes can precede a single notification.
async function openWindow() {
  vi.resetModules();
  const add = vi.spyOn(window, "addEventListener");
  const { useNotifications, forgetNotices } = await import("./store");
  const { markDeleted } = await import("../agents/history/deleted");
  const handler = add.mock.calls.find(([name]) => name === "storage")?.[1];
  add.mockRestore();
  if (typeof handler !== "function") throw Error("missing storage handler");
  window.removeEventListener("storage", handler);
  const get = useNotifications.getState;
  return {
    get,
    forget: (id: string) => {
      markDeleted([id]);
      forgetNotices();
    },
    refresh: () => handler.call(window, new StorageEvent("storage", { key, storageArea: localStorage })),
    snapshot: (...items: ReturnType<typeof approval>[]) =>
      get().pushOnceBatch(items, { ids: items.map((item) => item.id), atStart: new Set(get().pendingScheduleIds) }),
  };
}

function interceptWrite(...steps: (() => void)[]) {
  const save = Storage.prototype.setItem;
  const write = vi.spyOn(Storage.prototype, "setItem");
  for (const step of steps)
    write.mockImplementationOnce(function (this: Storage, name, value) {
      expect(name).toBe(key);
      step();
      save.call(this, name, value);
    });
  return write;
}

function fail() {
  throw new DOMException("quota", "QuotaExceededError");
}

beforeEach(() => localStorage.removeItem(key));

test("a stale window cannot restore a deleted task when it repairs overlapping writes", async () => {
  const main = await openWindow();
  main.get().push(agent);
  const other = await openWindow();
  interceptWrite(() => main.forget("a"));
  other.get().push(error("kept"));
  other.forget("a");
  main.refresh();
  other.refresh();
  other.get().push(agent);
  main.refresh();
  for (const win of [main, other, await openWindow()]) {
    expect(win.get().items.map((item) => item.key)).toEqual(["error:kept"]);
    expect(win.get().receipts).toEqual([]);
    expect(win.get().unread).toBe(1);
  }
  expect(localStorage.getItem(key)).not.toContain("완료");
});

for (const notice of [agent, run])
  for (const clock of [900, 1100]) {
    test.each(["single", "local", "remote"])(
      `a failed %s write keeps the new ${notice.kind} ahead of 100 old notices at clock ${clock}`,
      async (side) => {
        const now = vi.spyOn(Date, "now").mockReturnValue(1000);
        const main = await openWindow();
        main.get().pushBatch(Array.from({ length: 100 }, (_, i) => error(i)));
        main.get().markAllRead();
        const popout = await openWindow();
        interceptWrite(fail);
        if (side === "remote") popout.get().push(error("new"));
        now.mockReturnValue(clock);
        if (notice.kind === "run") main.snapshot(notice);
        else main.get().push(notice);
        if (side === "single") main.get().push(error("new"));
        else {
          if (side === "local") popout.get().push(error("new"));
          const retry = side === "local" ? main : popout;
          retry.refresh();
          retry.get().markRead(error("new").key);
        }
        const fresh = await openWindow();
        const { items, unread } = fresh.get();
        expect(items).toHaveLength(100);
        expect(items.slice(0, 2)).toContainEqual(expect.objectContaining({ key: notice.key, read: false }));
        expect(items.slice(2).map((item) => item.key)).toEqual(Array.from({ length: 98 }, (_, i) => error(i).key));
        expect(unread).toBe(side === "single" ? 2 : 1);
      },
    );
  }

for (const source of ["live", "snapshot"]) {
  test.each([true, false])(`overlapping ${source} and error writes merge once, approval first = %s`, async (first) => {
    const main = await openWindow();
    const side = await openWindow();
    const post = () =>
      expect(source === "live" ? main.get().pushOnce(run) : main.snapshot(run).length === 1).toBe(true);
    const log = () => side.get().push(error("new"));
    const writes = interceptWrite(first ? post : log);
    if (first) log();
    else post();
    for (let i = 0; i < 3; i++) {
      main.refresh();
      side.refresh();
    }
    const fresh = await openWindow();
    for (const view of [main, side, fresh]) {
      const state = view.get();
      expect(state.items.map((item) => item.key).sort()).toEqual([error("new").key, run.key]);
      expect(state.unread).toBe(2);
      expect(state.scheduleReceipts).toEqual([run.id]);
      expect(state.pendingScheduleIds).toEqual([run.id]);
    }
    expect(fresh.snapshot(run)).toEqual([]);
    expect(writes.mock.calls.length).toBeLessThanOrEqual(3);
  });
}

test("a concurrent mark-all reads the old occurrence only", async () => {
  const main = await openWindow();
  main.get().push(error("old"));
  const side = await openWindow();
  interceptWrite(() => main.snapshot(run));
  side.get().markAllRead();
  main.refresh();
  side.refresh();
  const fresh = await openWindow();
  expect(fresh.get().items.map(({ key, read }) => [key, read])).toEqual([
    [run.key, false],
    [error("old").key, true],
  ]);
  expect(fresh.snapshot(run)).toEqual([]);
});

test("an overlapping clear still removes the previous history and its receipts", async () => {
  const main = await openWindow();
  main.snapshot(run);
  const side = await openWindow();
  interceptWrite(() => main.get().clear());
  side.get().push(error("new"));
  side.refresh();
  main.refresh();
  const fresh = await openWindow();
  expect(fresh.get()).toMatchObject({ items: [], scheduleReceipts: [], pendingScheduleIds: [], clearGeneration: 1 });
});

test("three overlapping writes survive delayed and repeated storage events", async () => {
  const main = await openWindow();
  const left = await openWindow();
  const right = await openWindow();
  const writes = interceptWrite(
    () => left.get().push(error("one")),
    () => main.snapshot(run),
  );
  right.get().push(error("two"));
  right.get().push(error("three"));
  for (let i = 0; i < 3; i++) {
    right.refresh();
    main.refresh();
    left.refresh();
  }
  const fresh = await openWindow();
  for (const view of [main, left, right, fresh]) {
    expect(
      view
        .get()
        .items.map((item) => item.key)
        .sort(),
    ).toEqual(["error:one", "error:three", "error:two", run.key]);
    expect(view.get().unread).toBe(4);
    expect(view.get().pendingScheduleIds).toEqual([run.id]);
  }
  expect(fresh.snapshot(run)).toEqual([]);
  expect(writes.mock.calls.length).toBeLessThanOrEqual(6);
});

test("a concurrent snapshot can retire an ID despite a late popout write", async () => {
  const main = await openWindow();
  main.snapshot(run);
  const side = await openWindow();
  interceptWrite(() => main.snapshot());
  side.get().push(error("one"));
  main.refresh();
  side.refresh();
  const fresh = await openWindow();
  expect(fresh.get().pendingScheduleIds).toEqual([]);
  expect(fresh.get().scheduleReceipts).toEqual([run.id]);
});

test("a late write based on an earlier revision cannot revive a retired ID after two more mutations", async () => {
  const main = await openWindow();
  main.snapshot(run);
  const side = await openWindow();
  interceptWrite(() => {
    main.snapshot();
    main.get().push(error("after"));
  });
  side.get().push(error("side"));
  main.refresh();
  side.refresh();
  const fresh = await openWindow();
  expect(fresh.get().pendingScheduleIds).toEqual([]);
  expect(
    fresh
      .get()
      .items.map((item) => item.key)
      .sort(),
  ).toEqual(["error:after", "error:side", run.key]);
});

test("a late write does not put an evicted approval back before 100 newer notices", async () => {
  const now = vi.spyOn(Date, "now").mockReturnValue(1000);
  const main = await openWindow();
  main.snapshot(run);
  const side = await openWindow();
  interceptWrite(() => {
    now.mockReturnValue(900);
    main.get().pushBatch(Array.from({ length: 100 }, (_, i) => error(i)));
    main.get().markAllRead();
  });
  side.get().push(error("side"));
  main.refresh();
  side.refresh();
  const fresh = await openWindow();
  expect(fresh.get().items.map((item) => item.key)).toEqual([
    "error:side",
    ...Array.from({ length: 99 }, (_, i) => error(i).key),
  ]);
  expect(fresh.get().pendingScheduleIds).toEqual([run.id]);
  expect(fresh.get().unread).toBe(1);
});

test("a temporary read denial cannot undo the other window's snapshot retirement", async () => {
  const main = await openWindow();
  main.snapshot(run);
  const side = await openWindow();
  side.snapshot();
  const writes = vi.spyOn(Storage.prototype, "setItem");
  vi.spyOn(Storage.prototype, "getItem").mockImplementationOnce(() => {
    throw new Error("denied");
  });
  main.get().push(error("local"));
  expect(writes).not.toHaveBeenCalled();
  main.refresh();
  main.get().markRead("error:local");
  const fresh = await openWindow();
  expect(fresh.get().pendingScheduleIds).toEqual([]);
  expect(fresh.get().items.map((item) => item.key)).toEqual(["error:local", run.key]);
});

test("opposite read marks preserve the order within a shared list after a clock reversal", async () => {
  const now = vi.spyOn(Date, "now").mockReturnValue(1000);
  const main = await openWindow();
  main.get().push(error("old"));
  now.mockReturnValue(900);
  main.get().push(error("new"));
  const side = await openWindow();
  interceptWrite(fail);
  main.get().markRead("error:old");
  side.get().markRead("error:new");
  main.refresh();
  main.get().clearIdleSnooze();
  const fresh = await openWindow();
  expect(fresh.get().items.map((item) => item.key)).toEqual(["error:new", "error:old"]);
  expect(fresh.get().unread).toBe(0);
});

test("a known legacy occurrence cannot displace its replacement merely because the wall clock reversed", async () => {
  const now = vi.spyOn(Date, "now").mockReturnValue(1000);
  const main = await openWindow();
  const old = { key: "agent:legacy", kind: "agent" as const, title: "이전", body: "" };
  main.get().push(old);
  main.get().markAllRead();
  now.mockReturnValue(900);
  interceptWrite(fail);
  main.get().push({ ...old, title: "새 작업" });
  main.get().push(error("new"));
  const fresh = await openWindow();
  expect(fresh.get().items[1]).toMatchObject({ key: old.key, title: "새 작업", read: false });
});

test("a denied follow-up after an overlapping write keeps both unsaved changes", async () => {
  const main = await openWindow();
  const side = await openWindow();
  interceptWrite(() => {
    main.snapshot(run);
  });
  side.get().push(error("side"));
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(fail);
  main.get().push(error("after"));
  main.refresh();
  main.get().markRead("error:after");
  const fresh = await openWindow();
  expect(
    fresh
      .get()
      .items.map((item) => item.key)
      .sort(),
  ).toEqual(["error:after", "error:side", run.key]);
  expect(fresh.get().pendingScheduleIds).toEqual([run.id]);
  expect(fresh.get().unread).toBe(2);
});

test("a second interruption during repair keeps the new work and repeated storage events settle", async () => {
  const main = await openWindow();
  const side = await openWindow();
  const third = await openWindow();
  const writes = interceptWrite(() => main.snapshot(run));
  side.get().push(error("side"));
  writes.mockRestore();
  const repair = interceptWrite(() => third.get().push(error("other")));
  for (let i = 0; i < 4; i++) {
    main.refresh();
    third.refresh();
    side.refresh();
  }
  const fresh = await openWindow();
  expect(
    fresh
      .get()
      .items.map((item) => item.key)
      .sort(),
  ).toEqual(["error:other", "error:side", run.key]);
  expect(fresh.get().pendingScheduleIds).toEqual([run.id]);
  // Two repairs and the intervening write. Further storage events only read.
  expect(repair).toHaveBeenCalledTimes(3);
});

test("a displaced writer accepts later evictions without growing storage or retaining a second message", async () => {
  const first = await openWindow();
  first.snapshot(run);
  for (let i = 0; i < 16; i++) {
    const next = await openWindow();
    next.get().push(error(i));
  }
  const last = await openWindow();
  last.snapshot();
  last.get().pushBatch(Array.from({ length: 100 }, (_, i) => error(i + 100)));
  const raw = localStorage.getItem(key)!;
  const record = JSON.parse(raw);
  expect(localStorage.length).toBe(1);
  expect(record.version).toBe(0);
  expect(record.state.writers).toHaveLength(16);
  expect(record.state.writers.flat().every(Number.isSafeInteger)).toBe(true);
  expect(raw).not.toContain(run.body);
  const writes = vi.spyOn(Storage.prototype, "setItem");
  first.refresh();
  expect(writes).not.toHaveBeenCalled();
  expect(first.get().pendingScheduleIds).toEqual([]);
  expect(first.get().items).toEqual(last.get().items);
});

test("a competing repair cannot strand a new item behind a missing shared entry in a full list", async () => {
  const now = vi.spyOn(Date, "now").mockReturnValue(1000);
  const main = await openWindow();
  main.get().pushBatch(Array.from({ length: 100 }, (_, i) => error(i)));
  main.get().markAllRead();
  const left = await openWindow();
  const right = await openWindow();
  const base = localStorage.getItem(key)!;
  // All three writers saw the same initial value. Delay the main commit
  // until the first repair has already merged the two side notices.
  main.snapshot(run);
  const late = localStorage.getItem(key)!;
  localStorage.setItem(key, base);
  now.mockReturnValue(800);
  left.get().push(error("left"));
  localStorage.setItem(key, base);
  now.mockReturnValue(900);
  right.get().push(error("right"));
  left.refresh();
  expect(
    left
      .get()
      .items.slice(0, 2)
      .map((item) => item.key),
  ).toEqual(["error:right", "error:left"]);
  localStorage.setItem(key, late);
  for (let i = 0; i < 3; i++) {
    left.refresh();
    right.refresh();
    main.refresh();
  }
  const fresh = await openWindow();
  expect(
    fresh
      .get()
      .items.slice(0, 3)
      .map((item) => item.key)
      .sort(),
  ).toEqual(["error:left", "error:right", run.key]);
  expect(fresh.get().items).toHaveLength(100);
  expect(fresh.get().unread).toBe(3);
});

for (const [from, to] of [
  ["none", "seq"],
  ["none", "stamp"],
  ["seq", "none"],
  ["stamp", "none"],
] as const) {
  test.each(["quota", "main-first", "side-first"])(
    `a shared ${from} occurrence yields to its ${to} replacement on clock reversal (%s)`,
    async (race) => {
      const oldStamp = from === "none" ? undefined : { atMs: 500, ...(from === "seq" ? { seq: 1 } : {}) };
      const nextStamp = to === "none" ? undefined : { atMs: 550, ...(to === "seq" ? { seq: 2 } : {}) };
      const old = { ...agent, title: "이전", body: "이전 본문", attention: oldStamp, read: true, atMs: 1000 };
      const next = { ...agent, title: "새 작업", body: "새 본문", attention: nextStamp };
      localStorage.setItem(key, JSON.stringify({ version: 0, state: { items: [old] } }));
      const main = await openWindow();
      const side = await openWindow();
      vi.spyOn(Date, "now").mockReturnValue(900);
      const post = () => main.get().push(next);
      const log = () => side.get().push(error("side"));
      if (race === "quota") {
        interceptWrite(fail);
        post();
        main.get().push(error("after"));
      } else {
        interceptWrite(race === "main-first" ? post : log);
        if (race === "main-first") log();
        else post();
      }
      main.refresh();
      side.refresh();
      main.refresh();
      for (const view of [main, side, await openWindow()]) {
        const state = view.get();
        expect(state.items.find((item) => item.key === agent.key)).toMatchObject({ ...next, atMs: 900, read: false });
        expect(state.receipts).toEqual([{ key: agent.key, attention: nextStamp ?? oldStamp }]);
        expect(state.unread).toBe(2);
      }
    },
  );
}

test.each([false, true])("a racing popout error preserves corrected agent names (read = %s)", async (read) => {
  const main = await openWindow();
  main.get().push({ ...agent, body: "claude — 승인 대기" });
  const initial = main.get().items[0]!;
  const side = await openWindow();
  if (read) side.get().markRead(agent.key);
  const body = "devbox · Claude Code — 승인 대기";
  const rename = () => main.get().pushBatch([], () => body);
  const log = () => side.get().push(error("new"));
  // The popout repairs an unread item. In reverse order the main window repairs a read item.
  interceptWrite(read ? rename : log);
  if (read) log();
  else rename();
  side.refresh();
  main.refresh();
  side.refresh();
  for (const view of [main, side, await openWindow()]) {
    const state = view.get();
    expect(state.unread).toBe(read ? 1 : 2);
    expect(state.receipts).toEqual([{ key: agent.key, attention: agent.attention }]);
    expect(state.items[1]?.body).toBe(body);
    expect(state.items).toMatchObject([
      { ...error("new"), read: false },
      { ...initial, body, read },
    ]);
  }
});

test("a concurrent read mark and name correction both survive the repair", async () => {
  const main = await openWindow();
  main.get().push({ ...agent, body: "claude — 승인 대기" });
  const side = await openWindow();
  const body = "devbox · Claude Code — 승인 대기";
  interceptWrite(() => main.get().pushBatch([], () => body));
  side.get().markRead(agent.key);
  main.refresh();
  side.refresh();
  for (const view of [main, side, await openWindow()]) {
    expect(view.get().unread).toBe(0);
    expect(view.get().items[0]?.body).toBe(body);
    expect(view.get().items).toMatchObject([{ ...agent, body, read: true }]);
  }
});

test("an older name correction never reaches a later occurrence at the same time", async () => {
  vi.spyOn(Date, "now").mockReturnValue(1000);
  const main = await openWindow();
  main.get().push(agent);
  const side = await openWindow();
  const next = { ...agent, body: "다음 요청", attention: { ...agent.attention, seq: 3 } };
  interceptWrite(() => main.get().pushBatch([], () => "보완한 이름"));
  side.get().push(next);
  main.refresh();
  side.refresh();
  for (const view of [main, side, await openWindow()]) {
    expect(view.get().items).toMatchObject([{ ...next, read: false }]);
    expect(view.get().items[0]).not.toHaveProperty("namesRestored");
    expect(view.get().receipts).toEqual([{ key: next.key, attention: next.attention }]);
  }
});

test("an overlapping clear wins over a late name correction", async () => {
  const main = await openWindow();
  main.get().push(agent);
  const side = await openWindow();
  interceptWrite(() => side.get().clear());
  main.get().pushBatch([], () => "보완한 이름");
  side.refresh();
  main.refresh();
  for (const view of [main, side, await openWindow()])
    expect(view.get()).toMatchObject({ items: [], receipts: [], unread: 0, clearGeneration: 1 });
});

test("a name correction marks only changed, stamped agent notices in version zero", async () => {
  const old = { ...agent, key: "agent:old", body: "구형", attention: undefined, read: true, atMs: 42 };
  localStorage.setItem(key, JSON.stringify({ version: 0, state: { items: [old] } }));
  const main = await openWindow();
  main.get().pushBatch([agent, error("unchanged")]);
  main.get().pushBatch([], (item) => item.body);
  expect(localStorage.getItem(key)).not.toContain("namesRestored");
  main.get().pushBatch([], () => "보완한 이름");
  const fresh = await openWindow();
  expect(fresh.get().items).toMatchObject([
    { ...agent, body: "보완한 이름", namesRestored: true },
    error("unchanged"),
    old,
  ]);
  expect(JSON.parse(localStorage.getItem(key)!).version).toBe(0);
});

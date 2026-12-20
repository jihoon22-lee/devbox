import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "vault", path: "note.md" };
const policy = { kind: "note" } as const;
const store = () => useDocuments.getState();
const doc = () => store().find(key);
const accept = () => store().acceptNoteHandoff(key, () => visible, Date.now() + 3000);
let visible: boolean;
let daemon: FakeDocumentsDaemon;
let journal: OfflineJournal;
let stop: () => void;

function pause() {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  return { resume, wait };
}

beforeEach(async () => {
  vi.useFakeTimers();
  visible = true;
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, "previous");
  journal = memoryJournal();
  stop = store().connect(daemon, { journal, windowId: "popout" });
  store().open(key, policy);
  await store().settled();
  const leaseId = doc()!.leaseId!;
  const main = await daemon.call("documents.take", { key, policy, windowId: "main" });
  daemon.emit("documents.lease_lost", { key, leaseId });
  await store().settled();
  await daemon.call("documents.release", { leaseId: main.leaseId! });
  expect(doc()).toMatchObject({ state: "ReadOnly", text: "previous" });
  daemon.write(key, "saved");
  daemon.calls = [];
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function change(text?: string) {
  if (!text) daemon.files.clear();
  daemon.emit("documents.changed", { key, rev: text ? daemon.write(key, text) : null });
}

test("an ordinary read-only editor still skips notifications matching its current bytes", async () => {
  change("previous");
  await store().settled();
  expect(daemon.calls).toEqual([]);
});

for (const stage of ["claim", "journal"]) {
  test.each(["revert", "previous read", "deleted", "changed again", "same"])(
    "a restore during the " + stage + " checks the offered revision (%s)",
    async (action) => {
      const gate = pause();
      const first = pause();
      const call = daemon.call.bind(daemon);
      if (stage === "journal")
        vi.spyOn(journal, "get").mockImplementationOnce(async () => {
          await gate.wait;
          return undefined;
        });
      vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
        const response = await call(method, params);
        if (stage === "claim" && method === "documents.claim") await gate.wait;
        if (method === "documents.read" && daemon.count(method) === 1 && action === "previous read") await first.wait;
        return response;
      });
      const result = accept();
      await vi.advanceTimersByTimeAsync(325);
      if (action === "previous read") store().dispatch(doc()!.id, { type: "resync" });
      change("previous");
      if (action === "deleted") change();
      if (action === "changed again") change("outside");
      if (action === "same") change("saved");
      await vi.advanceTimersByTimeAsync(125);
      first.resume();
      gate.resume();
      expect(await result).toBe(action === "same");
      await store().settled();
      if (action === "same") expect(doc()).toMatchObject({ state: "Clean", text: "saved" });
      else {
        expect(doc()?.state).toBe("ReadOnly");
        expect(daemon.leases.size).toBe(0);
        if (action !== "deleted") expect(doc()?.text).toBe(daemon.files.get(keyId(key))?.text);
      }
      expect(daemon.count("documents.save")).toBe(0);
      expect(daemon.count("documents.renew")).toBe(0);
    },
  );
}

async function delayedJournal(ms: number) {
  const gate = pause();
  const read = journal.get.bind(journal);
  vi.spyOn(journal, "get").mockImplementationOnce(async (key) => {
    await gate.wait;
    return read(key);
  });
  const result = accept();
  await vi.advanceTimersByTimeAsync(ms);
  expect(doc()?.state).toBe("ReadOnly");
  expect(daemon.leases.size).toBe(1);
  return { result, resume: gate.resume, leaseId: [...daemon.leases.keys()][0]! };
}

test.each(["expired", "successor", "manual", "refused", "live"])(
  "a delayed journal checks lease ownership before editing (%s)",
  async (action) => {
    const { result, resume, leaseId } = await delayedJournal(
      action === "live" ? 59_000 : action === "manual" ? 5_000 : 61_000,
    );
    // The daemon can expire or transfer a lease before the notification arrives.
    if (action === "expired" || action === "successor") daemon.leases.delete(leaseId);
    if (action === "successor") await daemon.call("documents.claim", { key, policy, windowId: "main" });
    if (action === "manual") await daemon.call("documents.take", { key, policy, windowId: "main" });
    if (action === "refused") daemon.failing.set("documents.renew", "internal");
    resume();
    expect(await result).toBe(action === "live");
    await store().settled();
    expect(daemon.of("documents.renew")).toEqual([{ leaseIds: [leaseId] }]);
    expect(daemon.count("documents.take")).toBe(action === "manual" ? 1 : 0);
    expect(daemon.count("documents.save")).toBe(0);
    if (action === "live") expect(doc()).toMatchObject({ state: "Clean", text: "saved", leaseId });
    else {
      expect(doc()).toMatchObject({ state: "ReadOnly", text: "previous" });
      expect([...daemon.leases.values()].map((owner) => owner.window)).toEqual(
        action === "successor" || action === "manual" ? ["main"] : [],
      );
    }
  },
);

test.each([
  "revert",
  "changed",
  "delete",
  "move",
  "hidden",
  "close",
  "disconnect",
  "lost",
  "draft",
  "match",
  "stale-reply",
])("checking late ownership cannot activate a stale note (%s)", async (action) => {
  const gate = pause();
  const read = pause();
  const call = daemon.call.bind(daemon);
  let checking = false;
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.renew") {
      checking = true;
      await gate.wait;
    }
    if (method === "documents.read") await read.wait;
    return reply;
  });
  const { result, resume, leaseId } = await delayedJournal(5000);
  resume();
  await vi.advanceTimersByTimeAsync(0);
  const before = doc()?.state;
  if (action === "revert") change("previous");
  if (action === "changed") change("outside");
  if (action === "delete") change();
  if (action === "match") change("saved");
  if (action === "move") daemon.move(key, { root: "vault", path: "next.md" });
  if (action === "hidden") visible = false;
  const closing = action === "close" ? store().prepareWindowClose() : undefined;
  if (action === "disconnect") {
    daemon.disconnect();
    daemon.reconnect();
  }
  if (action === "lost" || action === "stale-reply") {
    await call("documents.take", { key, policy, windowId: "main" });
    if (action === "lost") daemon.emit("documents.lease_lost", { key, leaseId });
    else await vi.advanceTimersByTimeAsync(61_000);
  }
  if (action === "draft") await journal.put(key, { kind: "draft", text: "protected", seq: 1, baseRev: doc()!.diskRev });
  gate.resume();
  await vi.advanceTimersByTimeAsync(0);
  const waiting = doc()?.state;
  read.resume();
  const accepted = await result;
  if (closing) expect(await closing).toBe(true);
  await store().settled();
  expect(checking).toBe(true);
  expect(before).toBe("ReadOnly");
  expect(accepted).toBe(action === "match");
  if (action === "match") {
    expect(waiting).toBe("ReadOnly");
    expect(doc()).toMatchObject({ state: "Clean", text: "saved", leaseId });
  } else if (action === "lost" || action === "stale-reply") {
    expect([...daemon.leases.values()].map((held) => held.window)).toEqual(["main"]);
  } else expect(daemon.leases.size).toBe(0);
  if (action === "draft") expect(await journal.get(key)).toMatchObject({ text: "protected" });
  expect(daemon.count("documents.save")).toBe(0);
  expect(store().closingDocs).toEqual({});
});

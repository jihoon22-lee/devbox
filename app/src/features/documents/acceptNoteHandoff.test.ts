import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "vault", path: "note.md" };
const moved = { root: "vault", path: "moved.md" };
const policy = { kind: "note" } as const;
const docs = () => useDocuments.getState();
const doc = () => docs().find(key);
const accept = () => docs().acceptNoteHandoff(key, () => visible);
let visible: boolean;
let daemon: FakeDocumentsDaemon;
let journal: OfflineJournal;
let stop: () => void;
let old: string;

beforeEach(async () => {
  vi.useFakeTimers();
  visible = true;
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, "original");
  journal = memoryJournal();
  stop = docs().connect(daemon, { journal, windowId: "popout" });
  docs().open(key, policy);
  await docs().settled();
  old = doc()!.leaseId!;
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function release() {
  const main = await daemon.call("documents.take", { key, policy, windowId: "main" });
  daemon.emit("documents.lease_lost", { key, leaseId: old });
  await docs().settled();
  await daemon.call("documents.release", { leaseId: main.leaseId! });
  expect(doc()?.state).toBe("ReadOnly");
  daemon.calls = [];
}

async function delayedClaim(saved?: string, read?: () => Promise<void>) {
  await release();
  if (saved) daemon.write(key, saved);
  const call = daemon.call.bind(daemon);
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.claim" && daemon.count("documents.claim") === 1) await wait;
    if (method === "documents.read") await read?.();
    return reply;
  });
  const result = accept();
  await vi.advanceTimersByTimeAsync(0);
  expect(daemon.count("documents.claim")).toBe(1);
  expect(docs().closingDocs[doc()!.id]).toBe(true);
  expect(await accept()).toBe(false);
  docs().take(key);
  expect(daemon.count("documents.take")).toBe(0);
  return { result, resume, leaseId: [...daemon.leases.keys()][0]! };
}

test.each(["local", "server", "unreadable", "deleted", "io-error"])(
  "a %s change during transfer leaves the note and journals untouched",
  async (change) => {
    await release();
    const before = doc();
    const draft = { seq: 3, baseRev: before!.diskRev, text: "keep this" };
    if (change === "local") await journal.put(key, { kind: "draft", ...draft });
    if (change === "server") daemon.journals.set(keyId(key), draft);
    if (change === "unreadable") daemon.readOnlyFiles.set(keyId(key), { reason: "encoding" });
    if (change === "deleted") daemon.files.clear();
    if (change === "io-error") vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("fixture"));
    expect(await accept()).toBe(false);
    await vi.advanceTimersByTimeAsync(62_000);
    expect(doc()).toBe(before);
    expect(daemon.leases.size).toBe(0);
    if (change === "local") expect(await journal.get(key)).toMatchObject(draft);
    if (change === "server") expect(daemon.journals.get(keyId(key))).toMatchObject(draft);
    expect(daemon.calls.map(({ method }) => method)).toEqual(
      change === "unreadable" ? ["documents.claim"] : ["documents.claim", "documents.release"],
    );
  },
);

test.each(["edited", "conflict", "merge", "recovery", "orphan"])(
  "a hidden %s state cannot trigger a claim",
  async (state) => {
    if (state === "recovery") {
      docs().close(key);
      await docs().settled();
      const draft = { seq: 4, baseRev: daemon.files.get(keyId(key))!.rev, text: "recover me" };
      daemon.journals.set(keyId(key), draft);
      docs().open(key, policy);
      await docs().settled();
      old = doc()!.leaseId!;
      expect(doc()?.state).toBe("Recovering");
    } else if (state === "orphan") {
      daemon.files.clear();
      daemon.emit("documents.changed", { key, rev: null });
      expect(doc()?.state).toBe("Orphaned");
    } else {
      docs().edit(key, "unsaved");
      if (state !== "edited") {
        const rev = daemon.write(key, "external");
        daemon.emit("documents.changed", { key, rev });
        await docs().settled();
        if (state === "merge")
          docs().dispatch(doc()!.id, { type: "mergeDraft", draft: { text: "merged", rev, editSeq: 1 } });
        expect(doc()?.state).toBe("Conflict");
      }
    }
    await release();
    const before = doc();
    expect(await accept()).toBe(false);
    expect(doc()).toBe(before);
    expect(daemon.calls).toEqual([]);
  },
);

test.each(["rename", "rename-back", "hidden", "close", "delete", "window-close", "disconnect"])(
  "a delayed claim after %s cannot edit or retain an untracked lease",
  async (change) => {
    const { result, resume } = await delayedClaim();
    if (change === "rename" || change === "rename-back") daemon.move(key, moved);
    if (change === "rename-back") daemon.move(moved, key);
    if (change === "hidden") visible = false;
    if (change === "close") docs().close(key);
    if (change === "delete") {
      daemon.files.clear();
      daemon.emit("documents.changed", { key, rev: null });
    }
    if (change === "disconnect") {
      daemon.disconnect();
      daemon.reconnect();
    }
    const closing = change === "window-close" ? docs().prepareWindowClose() : undefined;
    await vi.advanceTimersByTimeAsync(0);
    resume();
    expect(await result).toBe(false);
    if (closing) expect(await closing).toBe(true);
    await docs().settled();
    expect(daemon.leases.size).toBe(0);
    expect(docs().closingDocs).toEqual({});
    expect(daemon.count("documents.claim")).toBe(1);
    expect(daemon.count("documents.save")).toBe(0);
  },
);

test("a newer holder revokes the in-flight claim and is never taken over", async () => {
  const { result, resume, leaseId } = await delayedClaim();
  const rival = await daemon.call("documents.take", { key, policy, windowId: "rival" });
  daemon.emit("documents.lease_lost", { key, leaseId });
  resume();
  expect(await result).toBe(false);
  expect(await accept()).toBe(false);
  expect(doc()?.state).toBe("ReadOnly");
  expect([...daemon.leases.keys()]).toEqual([rival.leaseId]);
  expect(daemon.count("documents.take")).toBe(1);
  expect(daemon.count("documents.release")).toBe(0);
});

test("a new editor for the same note keeps its claim after the old reply", async () => {
  const { result, resume } = await delayedClaim();
  docs().close(key);
  docs().open(key, policy);
  await vi.advanceTimersByTimeAsync(0);
  docs().edit(key, "replacement");
  const next = doc();
  resume();
  expect(await result).toBe(false);
  await docs().settled();
  expect(doc()).toBe(next);
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
  expect(daemon.count("documents.release")).toBe(0);
});

test("a main save notification matching the pending reply still hands off the confirmed bytes", async () => {
  const { result, resume, leaseId } = await delayedClaim("saved in main");
  const rev = daemon.files.get(keyId(key))!.rev;
  expect(doc()!.text).toBe("original");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(0);
  resume();
  expect(await result).toBe(true);
  expect(doc()).toMatchObject({ text: "saved in main", state: "Clean", leaseId });
  expect(daemon.leases.size).toBe(1);
});

test("an expired request cannot start a late claim after a slow previous disk read", async () => {
  await release();
  const call = daemon.call.bind(daemon);
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    if (method === "documents.read") await wait;
    return call(method, params);
  });
  daemon.resync();
  const result = docs().acceptNoteHandoff(key, () => true, Date.now() + 200);
  await vi.advanceTimersByTimeAsync(500);
  resume();
  expect(await result).toBe(false);
  expect(daemon.count("documents.claim")).toBe(0);
});

test("reopening the old path after a rename cannot strand the moved provisional lease", async () => {
  const { result, resume } = await delayedClaim();
  daemon.move(key, moved);
  daemon.write(key, "new note at old path");
  docs().open(key, policy);
  await vi.advanceTimersByTimeAsync(0);
  const replacement = doc()!;
  expect(replacement.state).toBe("Clean");
  resume();
  expect(await result).toBe(false);
  await docs().settled();
  expect([...daemon.leases.keys()]).toEqual([replacement.leaseId]);
  expect(docs().find(moved)?.state).toBe("ReadOnly");
  expect(doc()?.text).toBe("new note at old path");
});

function pauseRead() {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  return { wait, resume };
}

test.each(["same", "different", "deleted", "failed", "draft", "other-owner"])(
  "a claim waits for a pending %s refresh before the lease is confirmed",
  async (next) => {
    const read = pauseRead();
    const { result, resume, leaseId } = await delayedClaim("saved", async () => {
      await read.wait;
      if (next === "failed") throw new Error("fixture");
    });
    if (next === "deleted") daemon.files.clear();
    if (next === "different") daemon.write(key, "newer bytes");
    daemon.resync();
    resume();
    await vi.advanceTimersByTimeAsync(10);
    const waiting = { state: doc()?.state, released: daemon.count("documents.release") };
    if (next === "draft") await journal.put(key, { kind: "draft", seq: 1, baseRev: doc()!.diskRev, text: "protected" });
    if (next === "other-owner") {
      await daemon.call("documents.take", { key, policy, windowId: "rival" });
      daemon.emit("documents.lease_lost", { key, leaseId });
    }
    read.resume();
    const accepted = await result;
    await docs().settled();
    expect(waiting).toEqual({ state: "ReadOnly", released: 0 });
    expect(accepted).toBe(next === "same");
    if (next === "same") expect(doc()).toMatchObject({ state: "Clean", text: "saved", leaseId });
    else expect(doc()?.state).toBe("ReadOnly");
    if (next === "different") expect(doc()?.text).toBe("newer bytes");
    if (next === "other-owner") expect([...daemon.leases.values()][0]?.window).toBe("rival");
    else if (next !== "same") expect(daemon.leases.size).toBe(0);
    if (next === "draft") expect(await journal.get(key)).toMatchObject({ text: "protected" });
  },
);

for (const order of ["reverse", "pending"] as const) {
  test.each(["same", "different", "deleted", "failed"])(
    "only the latest %s read decides a handoff with " + order + " replies",
    async (next) => {
      const first = pauseRead();
      const last = pauseRead();
      let reads = 0;
      const { result, resume } = await delayedClaim("saved", async () => {
        const n = ++reads;
        if (n === 1) return first.wait;
        await last.wait;
        if (next === "failed") throw new Error("fixture");
      });
      daemon.resync();
      await vi.advanceTimersByTimeAsync(0);
      if (next === "deleted") daemon.files.clear();
      if (next === "different") daemon.write(key, "latest external");
      daemon.emit("documents.changed", { key, rev: daemon.files.get(keyId(key))?.rev ?? null });
      await vi.advanceTimersByTimeAsync(0);
      expect(reads).toBe(2);
      if (order === "reverse") {
        last.resume();
        await vi.advanceTimersByTimeAsync(0);
      }
      first.resume();
      await vi.advanceTimersByTimeAsync(0);
      resume();
      await vi.advanceTimersByTimeAsync(10);
      const state = doc()?.state;
      if (order === "pending") last.resume();
      const accepted = await result;
      await docs().settled();
      if (order === "pending") expect(state).toBe("ReadOnly");
      expect(accepted).toBe(next === "same");
      if (next === "same") expect(doc()).toMatchObject({ text: "saved", state: "Clean" });
      else {
        expect(doc()?.state).toBe("ReadOnly");
        expect(daemon.leases.size).toBe(0);
        if (next === "different") expect(doc()?.text).toBe("latest external");
      }
    },
  );
}

test("a slow superseded read cannot delay or overwrite an accepted transfer", async () => {
  const first = pauseRead();
  let reads = 0;
  const { result, resume } = await delayedClaim("saved", async () => {
    if (++reads === 1) await first.wait;
  });
  daemon.write(key, "intermediate bytes");
  daemon.resync();
  resume();
  await vi.advanceTimersByTimeAsync(0);
  const rev = daemon.write(key, "saved");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(20);
  const ready = doc()?.state;
  first.resume();
  expect(await result).toBe(true);
  await docs().settled();
  expect(ready).toBe("Clean");
  expect(doc()).toMatchObject({ state: "Clean", text: "saved" });
});

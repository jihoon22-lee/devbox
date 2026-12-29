import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { type DocumentsStore, useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "project:p", path: "draft.ts" };
const policy = { kind: "code" } as const;
let daemon: FakeDocumentsDaemon;
let journal: OfflineJournal;
let a: DocumentsStore;
let b: DocumentsStore;
const stops: (() => void)[] = [];

beforeEach(async () => {
  vi.useFakeTimers();
  daemon = new FakeDocumentsDaemon();
  journal = memoryJournal();
  daemon.write(key, "disk");
  // The renderers share the daemon and IndexedDB, but each owns its own document store and writer.
  a = useDocuments.getState();
  vi.resetModules();
  b = (await import("./store")).useDocuments.getState();
  expect(a).not.toBe(b);
  stops.push(a.connect(daemon, { journal, windowId: "A" }), b.connect(daemon, { journal, windowId: "B" }));
  await settle();
});
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const settle = () => Promise.all([a.settled(), b.settled()]);

test("a failed read after moving an undecided draft stays retryable", async () => {
  const to = { ...key, path: "moved.ts" };
  const draft = { kind: "draft", seq: 3, baseRev: null, text: "only on device" } as const;
  await journal.put(key, draft);
  const id = a.open(key, policy);
  await a.settled();
  expect(a.find(key)?.state).toBe("Recovering");
  vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("aborted read")).mockRejectedValueOnce(new Error("again"));
  daemon.move(key, to);
  await settle();
  for (let attempt = 0; attempt < 2; attempt++) {
    expect(a.find(to)).toMatchObject({ state: "Loading", error: "internal" });
    a.dispatch(id, { type: "reconnected" });
    await settle();
  }
  expect(a.find(to)).toMatchObject({ state: "Recovering", recovery: { text: draft.text } });
  expect(await journal.get(to)).toEqual(draft);
  expect(daemon.count("documents.save")).toBe(0);
  expect(daemon.count("documents.journal_drop")).toBe(0);
});

const tick = async (store: DocumentsStore) => {
  store.dispatch(store.find(key)!.id, { type: "journalTick" });
  await store.settled();
};

async function openBoth() {
  a.open(key, policy);
  await a.settled();
  b.open(key, policy);
  await b.settled();
  expect(b.find(key)?.state).toBe("ReadOnly");
}

async function transfer(from: DocumentsStore, to: DocumentsStore) {
  const leaseId = from.find(key)!.leaseId!;
  to.take(key);
  await to.settled();
  daemon.emit("documents.lease_lost", { key, leaseId });
  await settle();
  expect(from.find(key)?.state).toBe("ReadOnly");
  expect(to.find(key)?.leaseId).toBeDefined();
}

async function discardInB() {
  await transfer(a, b);
  expect(b.find(key)?.recovery?.text).toBe("old");
  b.discard(key);
  await b.settled();
  expect(await journal.get(key)).toBeUndefined();
  expect(daemon.journals.size).toBe(0);
}

test("taking back a moved read-only tab retries an unavailable journal before editing", async () => {
  const to = { ...key, path: "taken.ts" };
  const draft = { kind: "draft", seq: 3, baseRev: null, text: "not on disk" } as const;
  await journal.put(key, draft);
  await openBoth();
  await transfer(a, b);
  daemon.move(key, to);
  await settle();
  expect(a.find(to)).toMatchObject({ state: "ReadOnly", awaitingJournal: true });
  vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("aborted read"));
  a.take(to);
  await settle();
  expect(a.find(to)).toMatchObject({ state: "Loading", error: "internal", awaitingJournal: true });
  const before = a.find(to)!.text;
  a.edit(to, "unverified edit");
  expect(a.find(to)).toMatchObject({ state: "Loading", text: before });
  a.dispatch(a.find(to)!.id, { type: "reconnected" });
  await settle();
  expect(a.find(to)).toMatchObject({ state: "Recovering", recovery: { text: draft.text } });
  expect(await journal.get(to)).toEqual(draft);
  expect(daemon.count("documents.save")).toBe(0);
  expect(daemon.count("documents.journal_drop")).toBe(0);
});

async function discardOfflineCopy() {
  await openBoth();
  daemon.disconnect();
  a.edit(key, "old");
  await tick(a);
  expect(await journal.get(key)).toMatchObject({ kind: "draft", text: "old" });
  daemon.reconnect();
  await settle();
  await discardInB();
}

async function conflict(store: DocumentsStore) {
  const rev = daemon.write(key, "outside");
  daemon.emit("documents.changed", { key, rev });
  await settle();
  expect(store.find(key)).toMatchObject({ state: "Conflict", disk: { text: "outside" } });
}

test.each(["discard", "disk", "keep"] as const)(
  "after B discards the offline copy, A can reclaim, edit and choose %s",
  async (choice) => {
    await discardOfflineCopy();
    await transfer(b, a);
    expect(a.find(key)).toMatchObject({ state: "Dirty", text: "old" });
    a.edit(key, "new");
    await tick(a);
    expect(daemon.journals.get(keyId(key))?.text).toBe("new");
    if (choice === "keep") {
      daemon.disconnect();
      expect(await a.closeSafely(key, "keep")).toBe(true);
      expect(await journal.get(key)).toMatchObject({ kind: "draft", text: "new" });
      return;
    }
    if (choice === "disk") {
      await conflict(a);
      daemon.disconnect();
      a.resolve(key, "disk");
      await settle();
      expect.soft(await journal.get(key)).toMatchObject({ kind: "tombstone", origin: a.find(key)?.journalOrigin });
      daemon.reconnect();
      await settle();
      expect(await a.closeSafely(key)).toBe(true);
    } else expect(await a.closeSafely(key, "discard")).toBe(true);
    a.open(key, policy);
    await a.settled();
    expect(a.find(key)).toMatchObject({ state: "Clean", text: choice === "disk" ? "outside" : "disk" });
    expect(await journal.get(key)).toBeUndefined();
    expect(daemon.journals.size).toBe(0);
  },
);

test.each(["absent", "failed", "retained"])(
  "reclaim checks a pending local recovery when the read is %s",
  async (read) => {
    await journal.put(key, { kind: "draft", seq: 1, baseRev: null, text: "old" });
    await openBoth();
    expect(a.find(key)?.recovery?.text).toBe("old");
    if (read === "retained") await transfer(a, b);
    else await discardInB();
    if (read === "failed") vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("read unavailable"));
    await transfer(b, a);
    if (read !== "absent") {
      expect(a.find(key)?.recovery?.text).toBe("old");
      return;
    }
    expect(a.find(key)?.recovery).toBeUndefined();
    a.restore(key);
    expect(a.find(key)).toMatchObject({ state: "Clean", text: "disk" });
    a.edit(key, "fresh edit");
    expect(await a.closeSafely(key, "discard")).toBe(true);
  },
);

test.each(["before", "after"] as const)(
  "a foreign draft or marker written %s A's reclaim stays protected",
  async (when) => {
    await discardOfflineCopy();
    const foreign = { kind: "draft", seq: 1, text: "other", baseRev: null } as const;
    if (when === "before") await journal.put(key, foreign);
    await transfer(b, a);
    if (when === "after") await journal.put(key, foreign);
    a.edit(key, "new");
    expect(await a.closeSafely(key, "discard")).toBe(false);
    expect(await journal.get(key)).toEqual(foreign);
    const marker = { kind: "tombstone", origin: "other", dropUpto: 1 } as const;
    await journal.put(key, marker);
    daemon.disconnect();
    await tick(a);
    expect(await a.closeSafely(key, "keep")).toBe(false);
    expect(await journal.get(key)).toEqual(marker);
  },
);

test.each(["matching", "different origin", "higher sequence"] as const)(
  "a failed disk choice in B suppresses only a matching daemon draft on A's reclaim (%s)",
  async (scenario) => {
    await openBoth();
    await transfer(a, b);
    b.edit(key, "rejected");
    await tick(b);
    await conflict(b);
    daemon.failing.set("documents.journal_drop", "internal");
    b.resolve(key, "disk");
    await settle();
    daemon.failing.clear();
    const id = keyId(key);
    const before = daemon.journals.get(id)!;
    expect(await journal.get(key)).toMatchObject({ kind: "tombstone", origin: before.origin, dropUpto: before.seq });
    if (scenario !== "matching") {
      const changed = scenario === "different origin" ? { origin: "another" } : { seq: before.seq + 1 };
      daemon.journals.set(id, { ...before, ...changed, text: "protected" });
    }
    await transfer(b, a);
    if (scenario === "matching") {
      expect(a.find(key)).toMatchObject({ state: "Clean", text: "outside" });
      expect(daemon.journals.size).toBe(0);
      expect(await journal.get(key)).toBeUndefined();
    } else {
      expect(a.find(key)?.recovery?.text).toBe("protected");
      expect(daemon.journals.get(id)?.text).toBe("protected");
    }
  },
);

test.each([false, true])(
  "a failed keep before the timer still leaves a recoverable draft after reconnect (arrived=%s)",
  async (arrived) => {
    await openBoth();
    a.edit(key, "keep me");
    const send = daemon.call.bind(daemon);
    const calls = vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
      if (method === "documents.journal" && !arrived) daemon.disconnect();
      const reply = await send(method, params);
      if (method !== "documents.journal") return reply;
      daemon.disconnect();
      throw new RpcError("connection_lost");
    });
    expect(await a.closeSafely(key, "keep")).toBe(false);
    calls.mockRestore();
    expect(daemon.count("documents.journal")).toBe(1);
    expect(daemon.journals.size).toBe(arrived ? 1 : 0);
    expect(await journal.get(key)).toBeUndefined();
    daemon.reconnect();
    await settle();
    await vi.advanceTimersByTimeAsync(300);
    await settle();
    expect(a.find(key)).toMatchObject({ state: "Dirty", text: "keep me" });
    if (!arrived) expect(daemon.count("documents.journal")).toBe(2);
    expect(daemon.journals.get(keyId(key))?.text).toBe("keep me");
  },
);

test.each(["claim reply", "device read"] as const)(
  "a transfer during the %s cannot consume the successor's entry",
  async (when) => {
    await openBoth();
    const successor = { kind: "draft", seq: 1, text: "disk", baseRev: null } as const;
    const send = daemon.call.bind(daemon);
    const revoke = async () => {
      const leaseId = [...daemon.leases.keys()][0]!;
      await send("documents.take", { key, policy, windowId: "C" });
      daemon.emit("documents.lease_lost", { key, leaseId });
      await journal.put(key, successor);
    };
    if (when === "claim reply") {
      vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
        const reply = await send(method, params);
        if (method === "documents.take") await revoke();
        return reply;
      });
    } else {
      vi.spyOn(journal, "get").mockImplementationOnce(async () => {
        await revoke();
        return successor;
      });
    }
    b.take(key);
    await settle();
    expect.soft(b.find(key)?.state).toBe("ReadOnly");
    expect(await journal.get(key)).toEqual(successor);
    expect(daemon.count("documents.journal_drop")).toBe(0);
  },
);

test("an earlier reconnect reply cannot replace the current lease", async () => {
  await openBoth();
  const send = daemon.call.bind(daemon);
  let release!: () => void;
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await send(method, params);
    if (method === "documents.claim" && !release)
      await new Promise<void>((resolve) => {
        release = resolve;
      });
    return reply;
  });
  daemon.disconnect();
  daemon.reconnect();
  await vi.advanceTimersByTimeAsync(0);
  expect(release).toBeTypeOf("function");
  daemon.disconnect();
  daemon.reconnect();
  await vi.advanceTimersByTimeAsync(0);
  const current = [...daemon.leases.keys()][0]!;
  expect(a.find(key)?.leaseId).toBe(current);
  release();
  await settle();
  expect(a.find(key)?.leaseId).toBe(current);
});

test("replaying a peer's confirmed marker also retires the removed copy in A's writer", async () => {
  await discardOfflineCopy();
  const origin = b.find(key)?.journalOrigin;
  await journal.put(key, { kind: "tombstone", origin, dropUpto: 3 });
  daemon.journals.set(keyId(key), { seq: 1, origin, baseRev: null, text: "rejected" });
  await transfer(b, a);
  expect(await journal.get(key)).toBeUndefined();
  expect(daemon.journals.size).toBe(0);
  a.edit(key, "fresh edit");
  await tick(a);
  expect(daemon.journals.get(keyId(key))?.text).toBe("fresh edit");
  expect(await a.closeSafely(key, "discard")).toBe(true);
});

test("the disconnected claim cannot consume a local draft while waiting for the device", async () => {
  await openBoth();
  const successor = { kind: "draft", seq: 1, text: "disk", baseRev: null } as const;
  vi.spyOn(journal, "get").mockImplementationOnce(async () => {
    daemon.disconnect();
    await journal.put(key, successor);
    return successor;
  });
  b.take(key);
  await settle();
  expect.soft(b.find(key)?.state).toBe("ReadOnly");
  expect(await journal.get(key)).toEqual(successor);
  expect(daemon.count("documents.journal_drop")).toBe(0);
});

test("a missing entry does not erase an edit that the device failed to store", async () => {
  await openBoth();
  daemon.disconnect();
  vi.spyOn(journal, "putIf").mockRejectedValueOnce(new Error("no space"));
  a.edit(key, "memory only");
  await tick(a);
  daemon.reconnect();
  await settle();
  expect(await journal.get(key)).toBeUndefined();
  await transfer(a, b);
  await transfer(b, a);
  expect(a.find(key)).toMatchObject({ state: "Dirty", text: "memory only" });
  a.save(key);
  await settle();
  expect(daemon.files.get(keyId(key))?.text).toBe("memory only");
});

test.each([false, true])("replay of a pending origin preserves the foreign draft (replaced=%s)", async (replaced) => {
  await openBoth();
  await transfer(a, b);
  const origin = b.find(key)?.journalOrigin;
  const saved = { kind: "draft", seq: 2, text: "unseen", baseRev: null } as const;
  const pendingDrop = { kind: "tombstone", origin: "older", pendingOrigin: origin, dropUpto: 1 } as const;
  await journal.put(key, { ...saved, pendingDrop });
  daemon.journals.set(keyId(key), { origin, seq: 1, baseRev: null, text: "rejected" });
  const next = { ...saved, text: "replacement" };
  if (replaced) {
    const send = daemon.call.bind(daemon);
    vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
      const reply = await send(method, params);
      if (method === "documents.journal_drop") await journal.put(key, next);
      return reply;
    });
  }
  await transfer(b, a);
  expect(a.find(key)?.state).toBe("Clean");
  expect(daemon.journals.size).toBe(0);
  a.edit(key, "new edit");
  expect(await a.closeSafely(key, "discard")).toBe(false);
  expect(await journal.get(key)).toEqual(replaced ? next : saved);
});

test.each(["matching server", "local only", "new local"] as const)(
  "B's discard retires A's pending recovery even if the device is not empty (%s)",
  async (scenario) => {
    const id = keyId(key);
    const baseRev = daemon.files.get(id)!.rev;
    const old = { seq: 1, text: "old", baseRev };
    await journal.put(key, { kind: "draft", ...old });
    if (scenario === "matching server") daemon.journals.set(id, { ...old, origin: "before-A" });
    await openBoth();
    expect(a.find(key)?.recovery).toMatchObject({ local: true, text: old.text });
    await transfer(a, b);
    expect(b.find(key)?.recovery?.text).toBe(old.text);
    if (scenario !== "new local") daemon.failing.set("documents.journal_drop", "internal");
    b.discard(key);
    await b.settled();
    daemon.failing.clear();
    if (scenario === "new local") {
      expect(await journal.get(key)).toBeUndefined();
      daemon.disconnect();
      b.edit(key, "new");
      await tick(b);
      daemon.reconnect();
      await settle();
    }
    const entry = await journal.get(key);
    expect(entry).toMatchObject(scenario === "new local" ? { kind: "draft", text: "new" } : { kind: "tombstone" });
    await transfer(b, a);
    expect(a.find(key)?.recovery).toBeUndefined();
    a.restore(key);
    expect(a.find(key)).toMatchObject({ state: "Clean", text: "disk" });
    expect(daemon.journals.size).toBe(0);
    a.edit(key, "later");
    const replayed = scenario === "matching server";
    expect(await a.closeSafely(key, "discard")).toBe(replayed);
    expect(await journal.get(key)).toEqual(replayed ? undefined : entry);
  },
);

test.each(["same", "text", "seq", "baseRev", "pending drop"] as const)(
  "a pending local choice requires matching text, sequence and revision (%s)",
  async (change) => {
    const baseRev = daemon.files.get(keyId(key))!.rev;
    const old = { kind: "draft", seq: 1, text: "old", baseRev } as const;
    await journal.put(key, old);
    await openBoth();
    await transfer(a, b);
    const entry = {
      ...old,
      text: change === "text" ? "replacement" : old.text,
      seq: change === "seq" ? 2 : old.seq,
      baseRev: { ...baseRev, ino: change === "baseRev" ? "other" : baseRev.ino },
      pendingDrop: change === "pending drop" ? { kind: "tombstone" as const, origin: "peer", dropUpto: 1 } : undefined,
    };
    await journal.put(key, entry);
    await transfer(b, a);
    if (change === "same" || change === "pending drop") {
      expect(a.find(key)?.recovery).toMatchObject({ local: true, text: "old" });
    } else {
      expect(a.find(key)?.recovery).toBeUndefined();
      a.edit(key, "later");
      expect(await a.closeSafely(key, "discard")).toBe(false);
    }
    expect(await journal.get(key)).toEqual(entry);
  },
);

test.each(["deleted", "recreated", "ready", "still failing", "conflict"] as const)(
  "a failed keep restarts only the journal timer when the file is %s",
  async (mode) => {
    await openBoth();
    const id = keyId(key);
    if (mode === "recreated") {
      daemon.files.delete(id);
      daemon.emit("documents.changed", { key, rev: null });
      await settle();
      expect(a.find(key)?.state).toBe("Orphaned");
    }
    a.edit(key, "keep me");
    if (mode === "conflict") await conflict(a);
    if (mode === "deleted" || mode === "recreated") {
      const send = daemon.call.bind(daemon);
      const calls = vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
        if (method === "documents.journal") daemon.disconnect();
        return send(method, params);
      });
      expect(await a.closeSafely(key, "keep")).toBe(false);
      calls.mockRestore();
      if (mode === "deleted") daemon.files.delete(id);
      else daemon.write(key, "changed elsewhere");
      daemon.reconnect();
    } else {
      daemon.failing.set("documents.journal", "internal");
      expect(await a.closeSafely(key, "keep")).toBe(false);
      if (mode !== "still failing") daemon.failing.clear();
    }
    await settle();
    const state = mode === "deleted" ? "Orphaned" : mode === "recreated" || mode === "conflict" ? "Conflict" : "Dirty";
    const disk = daemon.files.get(id);
    expect(a.find(key)).toMatchObject({ state, text: "keep me" });
    await vi.advanceTimersByTimeAsync(299);
    expect(daemon.count("documents.journal")).toBe(1);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(daemon.count("documents.journal")).toBe(2);
    const saved = mode === "still failing" ? await journal.get(key) : daemon.journals.get(id);
    expect(saved).toMatchObject({ text: "keep me" });
    await vi.advanceTimersByTimeAsync(3000);
    await settle();
    expect(daemon.count("documents.journal")).toBe(2);
    expect(daemon.count("documents.save")).toBe(0);
    expect(daemon.files.get(id)).toEqual(disk);
    expect(a.find(key)).toMatchObject({ state, text: "keep me" });
  },
);

test.each(["taken", "reopen", "moved draft"] as const)(
  "a claim waiting for the device follows its document through a rename (%s)",
  async (mode) => {
    await openBoth();
    const to = { ...key, path: "moved.ts" };
    const read = journal.get.bind(journal);
    let release!: () => void;
    const pause = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.spyOn(journal, "get").mockImplementationOnce(async () => {
      await pause;
      return read(key);
    });
    const movedId = b.find(key)!.id;
    b.take(key);
    await vi.advanceTimersByTimeAsync(0);
    const leaseId = [...daemon.leases.keys()][0]!;
    expect(daemon.leases.get(leaseId)?.window).toBe("B");
    if (mode === "moved draft") await journal.put(key, { kind: "draft", seq: 1, baseRev: null, text: "moved" });
    daemon.move(key, to);
    if (mode === "taken") {
      await daemon.call("documents.take", { key: to, windowId: "C", policy });
      daemon.emit("documents.lease_lost", { key: to, leaseId });
    }
    if (mode === "reopen") {
      daemon.write(key, "new file");
      b.open(key, policy);
    }
    await vi.advanceTimersByTimeAsync(0);
    release();
    await settle();
    expect(b.find(to)?.id).toBe(movedId);
    if (mode === "taken") {
      expect(b.find(to)?.state).toBe("ReadOnly");
      expect(b.find(to)?.leaseId).toBeUndefined();
      expect([...daemon.leases.values()][0]?.window).toBe("C");
    } else if (mode === "reopen") {
      expect(b.find(to)).toMatchObject({ state: "Clean", text: "disk" });
      expect(b.find(key)).toMatchObject({ state: "Clean", text: "new file" });
      expect(b.find(to)?.leaseId).not.toBe(b.find(key)?.leaseId);
    } else {
      expect(b.find(to)).toMatchObject({ state: "Recovering", recovery: { text: "moved" } });
      expect(await journal.get(to)).toMatchObject({ kind: "draft", text: "moved" });
    }
  },
);

test.each([0, 300])(
  "a deletion during reconnect never journals an already saved edit (elapsed=%i)",
  async (elapsed) => {
    await openBoth();
    a.edit(key, "already saved");
    a.save(key);
    await settle();
    await vi.advanceTimersByTimeAsync(elapsed);
    expect(a.find(key)?.state).toBe("Clean");
    daemon.disconnect();
    daemon.files.delete(keyId(key));
    daemon.reconnect();
    await settle();
    await vi.advanceTimersByTimeAsync(300);
    await settle();
    expect(a.find(key)?.state).toBe("Orphaned");
    expect(daemon.count("documents.journal")).toBe(0);
    expect(daemon.count("documents.save")).toBe(1);
  },
);

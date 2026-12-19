import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { claimed, d1, diskRev, opened, run, types } from "./machine-test-kit";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "project:p", path: "draft.ts" };
const policy = { kind: "code" } as const;
let daemon: FakeDocumentsDaemon;
let journal: OfflineJournal;
let stop: () => void;
const docs = () => useDocuments.getState();
const doc = () => docs().find(key)!;
beforeEach(async () => {
  vi.useFakeTimers();
  daemon = new FakeDocumentsDaemon();
  journal = memoryJournal();
  daemon.write(key, "disk");
  stop = docs().connect(daemon, { journal, windowId: "A" });
  docs().open(key, policy);
  await docs().settled();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
});

async function handoff(seq: number) {
  const leaseId = doc().leaseId!;
  const other = await daemon.call("documents.take", { key, windowId: "B", policy });
  daemon.emit("documents.lease_lost", { key, leaseId });
  await docs().settled();
  expect(doc().state).toBe("ReadOnly");
  await daemon.call("documents.journal", { leaseId: other.leaseId!, seq, baseRev: other.rev, text: "B kept" });
  await daemon.call("documents.release", { leaseId: other.leaseId! });
}

test.each([1, 2, 3])("take protects the other lease's seq %i after our seq 2 was saved", async (seq) => {
  docs().edit(key, "a");
  docs().edit(key, "aa");
  await vi.advanceTimersByTimeAsync(300);
  await docs().settled();
  docs().save(key);
  await docs().settled();
  expect(doc()).toMatchObject({ state: "Clean", journalSeq: 2 });
  await handoff(seq);
  docs().take(key);
  await docs().settled();
  expect(doc()).toMatchObject({ state: "Recovering", text: "aa", recovery: { seq, text: "B kept" } });
  docs().edit(key, "unapproved");
  docs().save(key);
  await vi.advanceTimersByTimeAsync(1300);
  await docs().settled();
  expect(await docs().closeSafely(key, "save")).toBe(false);
  expect(await docs().closeSafely(key, "keep")).toBe(false);
  expect(daemon.journals.get(keyId(key))?.text).toBe("B kept");
  expect(daemon.files.get(keyId(key))?.text).toBe("aa");
  docs().restore(key);
  docs().save(key);
  await docs().settled();
  expect(daemon.files.get(keyId(key))?.text).toBe("B kept");
  expect(daemon.journals.size).toBe(0);
});

test("a stale discard retry cannot erase a later owner's lower sequence after release", async () => {
  docs().edit(key, "a");
  docs().edit(key, "aa");
  await vi.advanceTimersByTimeAsync(300);
  daemon.failing.set("documents.journal_drop", "internal");
  docs().save(key);
  await docs().settled();
  expect(await journal.get(key)).toMatchObject({ kind: "tombstone", dropUpto: 2 });
  await handoff(1);
  daemon.failing.clear();
  daemon.disconnect();
  daemon.reconnect();
  await docs().settled();
  docs().take(key);
  await docs().settled();
  expect(daemon.journals.get(keyId(key))?.text).toBe("B kept");
  expect(doc()).toMatchObject({ state: "Recovering", recovery: { text: "B kept" } });
});

test("an offline save retry pauses for a different legacy draft and retains our original base", () => {
  const offline = run(
    opened().doc,
    { type: "edit", text: "one" },
    { type: "edit", text: "mine" },
    { type: "save" },
    { type: "saveFailed", code: "connection_lost" },
    { type: "reconnected" },
  ).doc;
  const journal = { seq: 1, text: "legacy draft", baseRev: d1, deferred: false };
  const back = run(offline, {
    type: "claimed",
    claimed: claimed({ leaseId: "L2", text: "outside", rev: diskRev("changed"), journal }),
  });
  expect(back.doc).toMatchObject({ state: "Recovering", text: "mine", recovery: { text: journal.text } });
  expect(types(back.effects)).toEqual(["offlineJournal"]);
  const kept = run(back.doc, { type: "discard" }, { type: "save" });
  expect(kept.effects).toContainEqual(expect.objectContaining({ type: "save", baseRev: d1, text: "mine" }));
});

test("a deferred reply from the old lease cannot fill a new owner's equal-sequence draft", () => {
  const journal = { seq: 1, text: null, baseRev: d1, deferred: true };
  const stale = { type: "journalLoaded" as const, leaseId: "L1", seq: 1, baseRev: d1, text: "old reply" };
  const back = run(
    opened({ journal }).doc,
    { type: "leaseLost", reason: "taken" },
    { type: "take" },
    { type: "claimed", claimed: claimed({ leaseId: "L2", journal }) },
    stale,
  );
  expect(back.doc.state).toBe("Recovering");
  expect(back.doc.recovery?.text).toBeUndefined();
  expect(back.effects).toContainEqual({ type: "journalRead", leaseId: "L2" });
  const current = run(back.doc, { ...stale, leaseId: "L2", text: "new draft" });
  expect(current.doc.recovery?.text).toBe("new draft");
});

test("a later lease cannot be hidden by an older origin's pending drop on open", () => {
  const entry = { kind: "tombstone" as const, origin: "old", dropUpto: 4 };
  const journal = { seq: 2, origin: "other", text: "theirs", baseRev: d1, deferred: false };
  for (const origin of ["old", undefined]) {
    const recovered = opened({ journal }, policy, { ...entry, origin });
    expect(recovered.doc).toMatchObject({ state: "Recovering", recovery: { text: "theirs" } });
    expect(types(recovered.effects)).toEqual(["claim"]);
  }
});

test("our earlier checkpoint never interrupts later edits across repeated lease renewals", async () => {
  docs().edit(key, "own checkpoint");
  await vi.advanceTimersByTimeAsync(300);
  await docs().settled();
  docs().edit(key, "later edit");
  for (let i = 0; i < 2; ++i) {
    daemon.disconnect();
    daemon.reconnect();
    await docs().settled();
    expect(doc()).toMatchObject({ state: "Dirty", text: "later edit" });
  }
  docs().save(key);
  await docs().settled();
  expect(daemon.files.get(keyId(key))?.text).toBe("later edit");
});

test("a previous recovery decision stands only for the exact draft already compared", () => {
  const journal = { seq: 1, origin: "old", text: "theirs", baseRev: d1, deferred: false };
  const mine = run(
    opened({ journal }).doc,
    { type: "restore" },
    { type: "edit", text: "mine" },
    { type: "reconnected" },
  ).doc;
  const renewed = run(mine, { type: "claimed", claimed: claimed({ journal, leaseId: "L2" }) });
  expect(renewed.doc).toMatchObject({ state: "Dirty", text: "mine" });
  const other = { ...journal, origin: "different", text: "other draft" };
  const next = run(renewed.doc, { type: "claimed", claimed: claimed({ journal: other, leaseId: "L3" }) });
  expect(next.doc).toMatchObject({ state: "Recovering", text: "mine", recovery: { text: "other draft" } });
  expect(types(next.effects)).toEqual(["offlineJournal"]);
});

test("equal offline and deferred sequences keep both drafts across a reconnect", () => {
  const journal = { seq: 4, origin: "other", text: null, baseRev: d1, deferred: true };
  const entry = { kind: "draft" as const, seq: 4, text: "on this device", baseRev: d1 };
  const pending = opened({ journal }, policy, entry).doc;
  const back = run(pending, { type: "reconnected" }, { type: "claimed", claimed: claimed({ leaseId: "L2", journal }) });
  expect(back.effects).toContainEqual({ type: "journalRead", leaseId: "L2" });
  const loaded = { type: "journalLoaded" as const, leaseId: "L2", seq: 4, baseRev: d1, text: "other draft" };
  const stale = run(back.doc, { ...loaded, origin: "old" });
  expect(stale.doc.recovery?.other?.text).toBeUndefined();
  const ready = run(stale.doc, { ...loaded, origin: "other" });
  expect(ready.doc.recovery).toMatchObject({ text: "on this device", other: { text: "other draft" } });
  expect(run(ready.doc, { type: "restore", which: "other" }).doc.text).toBe("other draft");
});

test("after a deferred read an identical draft needs no confirmation", () => {
  const journal = { seq: 2, origin: "other", text: null, baseRev: d1, deferred: true };
  const same = run(opened({ journal }).doc, {
    type: "journalLoaded",
    leaseId: "L1",
    seq: 2,
    origin: "other",
    baseRev: d1,
    text: "a",
  });
  expect(same.doc).toMatchObject({ state: "Clean", text: "a" });
  expect(types(same.effects)).toEqual(["journalDrop"]);
});

test("a pending local recovery survives losing the lease even when the daemon journal is gone", () => {
  const entry = { kind: "draft" as const, seq: 1, text: "on this device", baseRev: d1 };
  const back = run(
    opened({}, policy, entry).doc,
    { type: "leaseLost", reason: "taken" },
    { type: "take" },
    { type: "claimed", claimed: claimed({ leaseId: "L2" }) },
  );
  expect(back.doc).toMatchObject({ state: "Recovering", recovery: { text: entry.text } });
  expect(run(back.doc, { type: "restore" }).doc).toMatchObject({ state: "Dirty", text: entry.text });
});

test("a deferred draft identical to the interrupted code save resumes that save once", () => {
  const journal = { seq: 1, text: null, origin: "other", baseRev: d1, deferred: true };
  const waiting = run(
    opened({}, policy).doc,
    { type: "edit", text: "same" },
    { type: "save" },
    { type: "reconnected" },
    { type: "claimed", claimed: claimed({ leaseId: "L2", journal }) },
  ).doc;
  expect(waiting.state).toBe("Recovering");
  const loaded = { type: "journalLoaded" as const, leaseId: "L2", origin: "other", seq: 1, baseRev: d1, text: "same" };
  const back = run(waiting, loaded, loaded);
  expect(back.doc.state).toBe("Saving");
  expect(types(back.effects)).toEqual(["save"]);
});

async function restart() {
  stop();
  daemon.disconnect();
  daemon.reconnect();
  stop = docs().connect(daemon, { journal, windowId: "reopened" });
  await docs().settled();
  docs().open(key, policy);
  await docs().settled();
}

test("an unconfirmed legacy tombstone cannot hide or drop an unrelated legacy draft", async () => {
  const old = { kind: "tombstone" as const, dropUpto: 5 };
  const legacy = { seq: 1, text: "old B draft", baseRev: doc().diskRev };
  daemon.journals.set(keyId(key), legacy);
  await journal.put(key, old);
  await restart();
  expect(doc()).toMatchObject({ state: "Recovering", recovery: { text: legacy.text } });
  expect(daemon.journals.get(keyId(key))?.text).toBe(legacy.text);
  const untagged = opened({ journal: { ...legacy, deferred: false } }, policy, old);
  expect(untagged.doc.state).toBe("Recovering");
  expect(types(untagged.effects)).toEqual(["claim"]);
  docs().discard(key);
  await docs().settled();
  expect(daemon.journals.size).toBe(0);
  await restart();
  expect(doc().state).toBe("Clean");
});

test.each([false, true])("keeping mine drops only B, including after an offline retry (%s)", async (offline) => {
  docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  expect(doc()).toMatchObject({ state: "Recovering", text: "mine", recovery: { text: "B kept" } });
  const own = await journal.get(key);
  expect(own).toMatchObject({ kind: "draft", seq: 2, text: "mine" });
  if (offline) daemon.disconnect();
  docs().discard(key);
  await docs().settled();
  expect(daemon.count("documents.journal_drop")).toBe(1);
  expect(await journal.get(key)).toMatchObject(own!);
  if (!offline) expect(daemon.journals.size).toBe(0);
  // Relaunch before the next 300 ms journal tick.
  await restart();
  expect(daemon.journals.size).toBe(0);
  expect(await journal.get(key)).toEqual(own);
  expect(doc()).toMatchObject({ state: "Recovering", recovery: { text: "mine" } });
  expect(doc().recovery?.other).toBeUndefined();
});

test.each(["missed", "written", "close"])(
  "a lost journal reply cannot resurrect a discarded conflict (%s)",
  async (mode) => {
    const written = mode !== "missed";
    await handoff(1);
    docs().take(key);
    await docs().settled();
    docs().restore(key);
    docs().edit(key, "mine");
    const rev = daemon.write(key, "outside");
    daemon.emit("documents.changed", { key, rev });
    await docs().settled();
    expect(doc().state).toBe("Conflict");
    const send = daemon.call.bind(daemon);
    const calls = vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
      if (method === "documents.journal" && !written) daemon.disconnect();
      const reply = await send(method, params);
      if (method !== "documents.journal") return reply;
      daemon.disconnect();
      throw new RpcError("connection_lost");
    });
    if (mode === "close") expect(await docs().closeSafely(key, "keep")).toBe(false);
    else docs().dispatch(doc().id, { type: "journalTick" });
    await docs().settled();
    calls.mockRestore();
    expect(daemon.journals.get(keyId(key))?.text).toBe(written ? "mine" : "B kept");
    docs().resolve(key, "disk");
    await docs().settled();
    daemon.reconnect();
    await docs().settled();
    expect(await docs().closeSafely(key)).toBe(true);
    docs().open(key, policy);
    await docs().settled();
    expect(doc()).toMatchObject({ state: "Clean", text: "outside" });
    expect(daemon.journals.size).toBe(0);
  },
);

test.each([false, true])("reclaim removes a remotely discarded choice but keeps local edits (%s)", async (mine) => {
  if (mine) docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  expect(doc().recovery?.text).toBe("B kept");
  daemon.disconnect();
  daemon.journals.delete(keyId(key));
  daemon.reconnect();
  await docs().settled();
  expect(doc().recovery).toBeUndefined();
  docs().restore(key);
  expect(doc()).toMatchObject({ state: mine ? "Dirty" : "Clean", text: mine ? "mine" : "disk" });
  expect(daemon.count("documents.save")).toBe(0);
});

test("a lease transfer before the approved drop reaches the daemon keeps the retry with our draft", async () => {
  docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  // The same journal still exists, but another window now holds the lease.
  const other = await daemon.call("documents.take", { key, policy, windowId: "C" });
  docs().discard(key);
  await docs().settled();
  await daemon.call("documents.release", { leaseId: other.leaseId! });
  await restart();
  expect(daemon.journals.size).toBe(0);
  expect(doc().recovery?.text).toBe("mine");
  expect(doc().recovery?.other).toBeUndefined();
});

test("a fresh read-only opener taking its first lease honors an offline comparison decision", async () => {
  docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  daemon.disconnect();
  docs().discard(key);
  await docs().settled();
  stop();
  daemon.reconnect();
  await daemon.call("documents.claim", { key, policy, windowId: "C" });
  stop = docs().connect(daemon, { journal, windowId: "reopened" });
  await docs().settled();
  docs().open(key, policy);
  await docs().settled();
  expect(doc().state).toBe("ReadOnly");
  docs().take(key);
  await docs().settled();
  expect(doc().recovery?.text).toBe("mine");
  expect(doc().recovery?.other).toBeUndefined();
  expect(daemon.journals.size).toBe(0);
  docs().restore(key);
  docs().save(key);
  await docs().settled();
  expect(await journal.get(key)).toBeUndefined();
});

test.each(["discard", "save"] as const)("opening during the first pending drop still permits %s", async (choice) => {
  const baseRev = doc().diskRev;
  stop();
  daemon.disconnect();
  daemon.reconnect();
  daemon.journals.set(keyId(key), { origin: "writer-B", seq: 1, text: "B kept", baseRev });
  const pendingDrop = { kind: "tombstone" as const, origin: "writer-B", dropUpto: 1 };
  await journal.put(key, { kind: "draft", seq: 2, text: "mine", baseRev, pendingDrop });
  const send = daemon.call.bind(daemon);
  const delayed = vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    if (method === "documents.claim") await new Promise<void>((resolve) => setTimeout(resolve, 1));
    return send(method, params);
  });
  stop = docs().connect(daemon, { journal, windowId: "reopened" });
  docs().open(key, policy);
  await vi.advanceTimersByTimeAsync(1);
  await docs().settled();
  delayed.mockRestore();
  expect(doc().recovery?.text).toBe("mine");
  if (choice === "discard") docs().discard(key);
  else {
    docs().restore(key);
    docs().edit(key, "new edit");
    docs().save(key);
  }
  await docs().settled();
  expect(await docs().closeSafely(key)).toBe(true);
  await restart();
  expect(doc()).toMatchObject({ state: "Clean", text: choice === "discard" ? "disk" : "new edit" });
});

test("a peer completing only a pending drop does not invalidate ownership of my local draft", async () => {
  docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  daemon.disconnect();
  docs().discard(key);
  await docs().settled();
  const saved = await journal.get(key);
  if (saved?.kind !== "draft" || !saved.pendingDrop) throw new Error("missing pending drop");
  const { pendingDrop: _done, ...draft } = saved;
  // A different renderer completed the same drop, keeping the exact draft.
  daemon.journals.delete(keyId(key));
  await journal.put(key, draft);
  daemon.reconnect();
  await docs().settled();
  docs().edit(key, "new edit");
  docs().save(key);
  await docs().settled();
  expect(await journal.get(key)).toBeUndefined();
  await restart();
  expect(doc()).toMatchObject({ state: "Clean", text: "new edit" });
});

test("an immediate edit and save after keeping mine clears the superseded local copy", async () => {
  docs().edit(key, "mine");
  await handoff(1);
  docs().take(key);
  await docs().settled();
  docs().discard(key);
  docs().edit(key, "new edit");
  docs().save(key);
  await docs().settled();
  expect(await journal.get(key)).toBeUndefined();
  await restart();
  expect(doc()).toMatchObject({ state: "Clean", text: "new edit" });
});

test("a pending daemon drop blocks opening only the matching document", async () => {
  const independent = { ...key, path: "independent.ts" };
  daemon.write(independent, "other file");
  stop();
  daemon.disconnect();
  daemon.reconnect();
  await journal.put(key, { kind: "tombstone", origin: "old", dropUpto: 1 });
  let release!: () => void;
  const paused = new Promise<void>((resolve) => {
    release = resolve;
  });
  const send = daemon.call.bind(daemon);
  const delayed = vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    if (method === "documents.journal_drop") await paused;
    return send(method, params);
  });
  stop = docs().connect(daemon, { journal, windowId: "reopened" });
  docs().open(key, policy);
  docs().open(independent, policy);
  try {
    await vi.advanceTimersByTimeAsync(1);
    expect(docs().find(independent)?.state).toBe("Clean");
    expect(doc().state).toBe("Loading");
  } finally {
    release();
    await docs().settled();
    delayed.mockRestore();
  }
  expect(doc().state).toBe("Clean");
});

test("a deferred draft equal to the old display is still recoverable after deletion", () => {
  const journal = { seq: 1, text: null, origin: "old", baseRev: d1, deferred: true };
  const pending = run(
    opened({ journal }).doc,
    { type: "diskLoaded", rev: null, text: null },
    { type: "journalLoaded", leaseId: "L1", seq: 1, origin: "old", baseRev: d1, text: "a" },
  );
  expect(pending.doc).toMatchObject({ state: "Recovering", text: "a", recovery: { text: "a" } });
  expect(types(pending.effects)).not.toContain("journalDrop");
  expect(run(pending.doc, { type: "restore" }).doc.state).toBe("Orphaned");
});

test("restoring another window's new draft still allows note autosave", () => {
  const initial = opened({ text: "", rev: null }).doc;
  const journal = { seq: 1, text: "new note", origin: "other", baseRev: null, deferred: false };
  const restored = run(
    initial,
    { type: "leaseLost", reason: "taken" },
    { type: "claimed", claimed: claimed({ leaseId: "L2", text: "", rev: null, journal }) },
    { type: "restore" },
    { type: "saveTick" },
  );
  expect(restored.effects).toContainEqual(
    expect.objectContaining({ type: "save", expect: "absent", text: journal.text }),
  );
});

test("an empty deferred journal is distinct from a deleted file", () => {
  const journal = { seq: 1, text: null, origin: "old", baseRev: d1, deferred: true };
  const loaded = run(opened({ journal, rev: null, text: "" }).doc, {
    type: "journalLoaded",
    leaseId: "L1",
    seq: 1,
    origin: "old",
    baseRev: d1,
    text: "",
  });
  expect(loaded.doc).toMatchObject({ state: "Recovering", recovery: { text: "" } });
  expect(loaded.effects).toEqual([]);
});

test.each([d1, null])("an empty file or new note still matches an empty draft (rev=%j)", (rev) => {
  const journal = { seq: 1, text: "", origin: "other", baseRev: rev, deferred: false };
  const initial = opened({ journal, rev, text: "" });
  expect(initial.doc.state).toBe("Clean");
  const edited = run(initial.doc, { type: "edit", text: "content" }, { type: "saveTick" });
  expect(edited.doc.state).toBe("Saving");
});

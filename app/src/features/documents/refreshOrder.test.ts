import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Claimed } from "../../rpc/gen/rpc";
import { keyId, memoryJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "vault", path: "row.md" };
const prefix = "---\ndevbox-row: ops/a\nstate: done\n---\n";
const store = () => useDocuments.getState();
const doc = () => store().find(key)!;
let daemon: FakeDocumentsDaemon;
let journal: ReturnType<typeof memoryJournal>;
let stop: () => void;
function hold() {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  return { wait, resume };
}

beforeEach(async () => {
  vi.useFakeTimers();
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, prefix + "x");
  journal = memoryJournal();
  stop = store().connect(daemon, { journal, windowId: "main" });
  store().open(key, { kind: "note" });
  await store().settled();
  expect(doc().state).toBe("Clean");
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function deferRead() {
  const gate = hold();
  const send = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const response = await send(method, params);
    if (method === "documents.read" && daemon.count(method) === 1) await gate.wait;
    return response;
  });
  return gate.resume;
}

function deferClaim() {
  const gate = hold();
  const send = daemon.call.bind(daemon);
  let pending = true;
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const response = await send(method, params);
    if (pending && method === "documents.claim") {
      pending = false;
      await gate.wait;
    }
    return response;
  });
  return gate.resume;
}

test("a rename while reconnecting keeps both sides of a pending comparison", async () => {
  const resume = deferRead();
  store().edit(key, prefix + "local");
  const rev = daemon.write(key, prefix + "external");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(0);
  expect(doc().state).toBe("Conflict");
  expect(doc().disk).toBeUndefined();
  store().dispatch(doc().id, { type: "reconnected" });
  const to = { ...key, path: "moved.md" };
  daemon.move(key, to);
  resume();
  await store().settled();
  expect(store().find(to)).toMatchObject({
    state: "Conflict",
    text: prefix + "local",
    disk: { rev, text: prefix + "external" },
  });
  store().resolve(to, "disk");
  await store().settled();
  expect(store().find(to)).toMatchObject({ state: "Clean", text: prefix + "external", diskRev: rev });
});

test("a reconnect reply cannot revert a later disk read while the previous lease is cleared", async () => {
  const resume = deferClaim();
  store().dispatch(doc().id, { type: "reconnected" });
  await vi.advanceTimersByTimeAsync(0);
  expect(doc().leaseId).toBeUndefined();
  const rev = daemon.write(key, prefix + "changed");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(0);
  expect(doc().diskRev).toEqual(rev);
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", text: prefix + "changed", diskRev: rev });
  expect(daemon.leases.has(doc().leaseId!)).toBe(true);
  expect(daemon.count("documents.take")).toBe(0);
});

test.each([true, false])(
  "a claimed comparison distinguishes deletion from an empty file (deleted %s)",
  async (deleted) => {
    store().edit(key, prefix + "local");
    daemon.emit("documents.changed", { key, rev: daemon.write(key, "external") });
    await store().settled();
    expect(doc().state).toBe("Conflict");
    if (deleted) daemon.files.delete(keyId(key));
    else daemon.write(key, "");
    store().dispatch(doc().id, { type: "reconnected" });
    await store().settled();
    expect(doc().disk?.text).toBe(deleted ? null : "");
    store().resolve(key, "disk");
    await store().settled();
    expect(doc()).toMatchObject(deleted ? { state: "Conflict", text: prefix + "local" } : { state: "Clean", text: "" });
    if (deleted) expect(daemon.count("documents.journal_drop")).toBe(0);
  },
);

test.each(["changed", "resync"])("opening across %s cannot drop a draft matching only the old disk", async (event) => {
  const opening = { ...key, path: "opening.md" };
  const draft = { kind: "draft", seq: 1, text: "earlier", baseRev: daemon.write(opening, "earlier") } as const;
  await journal.put(opening, draft);
  const resume = deferClaim();
  store().open(opening, { kind: "note" });
  await vi.advanceTimersByTimeAsync(0);
  expect(store().find(opening)?.state).toBe("Loading");
  const rev = daemon.write(opening, "other");
  if (event === "changed") daemon.emit("documents.changed", { key: opening, rev });
  else daemon.resync();
  resume();
  await store().settled();
  expect(await journal.get(opening)).toEqual(draft);
  expect(store().find(opening)).toMatchObject({
    state: "Recovering",
    text: "other",
    diskRev: rev,
    recovery: { text: draft.text },
  });
  expect(daemon.count("documents.journal_drop")).toBe(0);
});

test("a read started before Delete cannot restore the previous saved body over its acknowledgement", async () => {
  const resume = deferRead();
  daemon.resync();
  expect(daemon.count("documents.read")).toBe(1);
  store().edit(key, prefix + "본문");
  store().edit(key, prefix);
  store().save(key);
  await vi.advanceTimersByTimeAsync(0);
  const ack = doc().diskRev;
  expect(doc()).toMatchObject({ state: "Clean", text: prefix });
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", text: prefix, diskRev: ack });
});

test("a delayed read of the previous disk version cannot undo a later refresh", async () => {
  const resume = deferRead();
  const change = (body: string) => {
    const rev = daemon.write(key, prefix + body);
    daemon.emit("documents.changed", { key, rev });
    return rev;
  };
  change("previous");
  await vi.advanceTimersByTimeAsync(0);
  const current = change("current");
  await vi.advanceTimersByTimeAsync(0);
  expect(doc().text).toBe(prefix + "current");
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", diskRev: current, text: prefix + "current" });
});

test.each(["active", "journal", "closed", "external"])(
  "a journal claim on the same lease respects a newer disk snapshot (%s)",
  async (state) => {
    const gate = hold();
    // The real daemon returns the existing lease to the same owner.
    const snapshot: Claimed = {
      key,
      text: doc().text,
      leaseId: doc().leaseId!,
      rev: doc().diskRev,
      eol: "lf",
      bom: false,
      journal:
        state === "active" || state === "external"
          ? null
          : { seq: 1, baseRev: doc().diskRev, text: prefix, deferred: false },
      readOnly: null,
      journalOrigin: doc().journalOrigin,
    };
    const send = daemon.call.bind(daemon);
    let offered = false;
    vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
      if (method !== "documents.claim" || offered) return send(method, params);
      offered = true;
      await gate.wait;
      return snapshot;
    });
    store().edit(key, prefix);
    store().dispatch(doc().id, { type: "journalFailed", seq: doc().editSeq, code: "documents.stale_journal" });
    await vi.advanceTimersByTimeAsync(0);
    expect(offered).toBe(true);
    if (state === "external") daemon.emit("documents.changed", { key, rev: daemon.write(key, prefix) });
    else store().save(key);
    await vi.advanceTimersByTimeAsync(0);
    expect(doc()).toMatchObject({ state: "Clean", text: prefix });
    if (state === "closed") {
      store().close(key);
      await vi.advanceTimersByTimeAsync(0);
      expect(daemon.leases.size).toBe(0);
    }
    gate.resume();
    await store().settled();
    if (state === "closed") {
      expect(store().find(key)).toBeUndefined();
      expect(daemon.leases.size).toBe(0);
      expect(daemon.count("documents.claim")).toBe(1);
      return;
    }
    expect(doc()).toMatchObject({ state: "Clean", text: prefix, diskRev: daemon.files.get(keyId(key))!.rev });
  },
);

test("reclaiming while a comparison is pending still lets the user choose the disk version", async () => {
  const resume = deferRead();
  store().edit(key, prefix + "local");
  const rev = daemon.write(key, prefix + "external");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(0);
  expect(doc()).toMatchObject({ state: "Conflict", text: prefix + "local" });
  store().dispatch(doc().id, { type: "reconnected" });
  await vi.advanceTimersByTimeAsync(0);
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Conflict", disk: { rev, text: prefix + "external" } });
  store().resolve(key, "disk");
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", text: prefix + "external", diskRev: rev });
});

test("an accepted claim supersedes a disk read issued on the previous lease", async () => {
  const resume = deferRead();
  daemon.resync();
  await vi.advanceTimersByTimeAsync(0);
  const rev = daemon.write(key, prefix + "new base");
  store().dispatch(doc().id, { type: "reconnected" });
  await vi.advanceTimersByTimeAsync(0);
  expect(doc()).toMatchObject({ state: "Clean", diskRev: rev });
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", text: prefix + "new base", diskRev: rev });
});

test("an external revert to the current base supersedes an in-flight read", async () => {
  const resume = deferRead();
  const changed = daemon.write(key, prefix + "outside");
  daemon.emit("documents.changed", { key, rev: changed });
  const reverted = daemon.write(key, prefix + "x");
  daemon.emit("documents.changed", { key, rev: reverted });
  resume();
  await store().settled();
  expect(doc()).toMatchObject({ state: "Clean", text: prefix + "x" });
});

test("a change during rename still offers the device draft on the new path", async () => {
  const from = { ...key, path: "draft.md" };
  const to = { ...key, path: "renamed.md" };
  const baseRev = daemon.write(from, "original");
  await journal.put(from, { kind: "draft", seq: 1, text: "draft", baseRev });
  store().open(from, { kind: "note" });
  await store().settled();
  const first = store().find(from)!;
  expect(first).toMatchObject({ state: "Recovering", recovery: { text: "draft" } });
  const gate = hold();
  const send = daemon.call.bind(daemon);
  let captured = false;
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    if (method !== "documents.claim" || captured) return send(method, params);
    captured = true;
    await gate.wait;
    return {
      key: to,
      rev: baseRev,
      text: "original",
      leaseId: first.leaseId!,
      eol: "lf",
      bom: false,
      journal: null,
      readOnly: null,
      journalOrigin: first.journalOrigin,
    } satisfies Claimed;
  });
  daemon.move(from, to);
  await vi.advanceTimersByTimeAsync(0);
  expect(captured).toBe(true);
  const rev = daemon.write(to, "new on disk");
  daemon.emit("documents.changed", { key: to, rev });
  gate.resume();
  await store().settled();
  expect(store().find(to)).toMatchObject({
    state: "Recovering",
    text: "new on disk",
    diskRev: rev,
    recovery: { text: "draft" },
  });
  expect(await journal.get(to)).toMatchObject({ text: "draft" });
});

test("a pending refresh follows a rename without applying bytes from the old path", async () => {
  const resume = deferRead();
  daemon.resync();
  await vi.advanceTimersByTimeAsync(0);
  const to = { ...key, path: "moved.md" };
  const rev = daemon.write(key, prefix + "moved");
  daemon.move(key, to);
  resume();
  await store().settled();
  expect(store().find(to)).toMatchObject({ state: "Clean", text: prefix + "moved", diskRev: rev });
});

test("a rejected journal already covered by a save cannot reclaim over later edits", async () => {
  store().edit(key, prefix + "본문");
  const saved = doc().editSeq;
  store().save(key);
  await store().settled();
  store().edit(key, prefix);
  store().dispatch(doc().id, {
    type: "journalFailed",
    seq: saved,
    leaseId: doc().leaseId,
    code: "documents.stale_journal",
  });
  await store().settled();
  expect(daemon.count("documents.claim")).toBe(1);
  expect(doc()).toMatchObject({ state: "Dirty", text: prefix });
});

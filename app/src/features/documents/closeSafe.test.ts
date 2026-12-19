import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { chooseDocumentClose, useClosePrompt } from "./closePrompt";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "project:p", path: "code.ts" };
let daemon: FakeDocumentsDaemon, journal: OfflineJournal, stop: () => void;
const docs = () => useDocuments.getState();
beforeEach(async () => {
  daemon = new FakeDocumentsDaemon();
  journal = memoryJournal();
  daemon.write(key, "disk");
  stop = docs().connect(daemon, { journal, windowId: "main" });
  docs().open(key, { kind: "code" });
  await docs().settled();
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
});

test("code does not autosave or silently save when a window closes without a choice", async () => {
  docs().edit(key, "draft");
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(key)?.text).toBe("draft");
  expect(docs().windowClosing).toBe(false);
});
test("keep awaits durable journal acknowledgement before removing the tab", async () => {
  docs().edit(key, "latest draft");
  daemon.disconnect();
  let release!: () => void;
  const original = journal.putIf.bind(journal);
  vi.spyOn(journal, "putIf").mockImplementation(async (...args) => {
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    return original(...args);
  });
  const closing = docs().closeSafely(key, "keep");
  await vi.waitFor(() => expect(release).toBeTypeOf("function"));
  expect(docs().find(key)?.text).toBe("latest draft");
  release();
  expect(await closing).toBe(true);
  expect(docs().find(key)).toBeUndefined();
  expect(await journal.get(key)).toMatchObject({ kind: "draft", text: "latest draft" });
  expect(daemon.files.get(keyId(key))?.text).toBe("disk");
});
test("keep fails safely when both journal destinations reject writes", async () => {
  docs().edit(key, "must stay");
  vi.spyOn(journal, "putIf").mockRejectedValue(new Error("fixture disk full"));
  daemon.failing.set("documents.journal", "internal");
  expect(await docs().closeSafely(key, "keep")).toBe(false);
  expect(docs().find(key)?.text).toBe("must stay");
  expect(daemon.count("documents.save")).toBe(0);
});
test("discard requires daemon drop acknowledgement and keeps the buffer on failure", async () => {
  docs().edit(key, "must stay");
  daemon.failing.set("documents.journal_drop", "internal");
  expect(await docs().closeSafely(key, "discard")).toBe(false);
  expect(docs().find(key)?.text).toBe("must stay");
  daemon.failing.delete("documents.journal_drop");
  expect(await docs().closeSafely(key, "discard")).toBe(true);
  expect(await journal.get(key)).toBeUndefined();
});
test("save close waits for the older write and then saves the latest buffer", async () => {
  const original = daemon.call.bind(daemon);
  let release!: () => void;
  let first = true;
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    if (method === "documents.save" && first) {
      first = false;
      await new Promise<void>((resolve) => {
        release = resolve;
      });
    }
    return original(method, params);
  });
  docs().edit(key, "first");
  docs().save(key);
  docs().edit(key, "second");
  const closing = docs().closeSafely(key, "save");
  expect(docs().find(key)?.text).toBe("second");
  release();
  expect(await closing).toBe(true);
  expect(daemon.of("documents.save").map((p) => p.text)).toEqual(["first", "second"]);
  expect(daemon.files.get(keyId(key))?.text).toBe("second");
});
test("native cancel while choosing leaves the code buffer and makes no save", async () => {
  docs().edit(key, "unapproved");
  let choosing = false;
  const close = docs().prepareWindowClose(async (_items, signal) => {
    choosing = true;
    return new Promise((resolve) => signal.addEventListener("abort", () => resolve(undefined), { once: true }));
  });
  await vi.waitFor(() => expect(choosing).toBe(true));
  docs().abortWindowClose();
  expect(await close).toBe(false);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(key)?.text).toBe("unapproved");
});

test.each(["late release", "lost release", "late acceptance", "late refusal"])(
  "note handoff with %s overlapping a cancelled code prompt keeps the editor",
  async (reply) => {
    const note = { root: "vault", path: "note.md" };
    daemon.write(note, "disk");
    const id = docs().open(note, { kind: "note" });
    await docs().settled();
    docs().edit(note, "latest");
    docs().edit(key, "unapproved");
    const call = daemon.call.bind(daemon);
    let resume!: () => void;
    const wait = new Promise<void>((resolve) => {
      resume = resolve;
    });
    const native = reply === "late acceptance" || reply === "late refusal";
    vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
      const result = await call(method, params);
      if (!native && method === "documents.release") {
        await wait;
        if (reply === "lost release") throw new Error("release reply lost");
      }
      return result;
    });
    const open = vi.fn(async () => {
      await wait;
      if (reply === "late acceptance")
        await call("documents.claim", { key: note, policy: { kind: "note" }, windowId: "peer" });
      return reply !== "late refusal";
    });
    const transfer = docs().closeSafely(note, "save", docs().find(note), open);
    await vi.waitFor(() => expect(native ? open.mock.calls.length : daemon.count("documents.release")).toBe(1), {
      interval: 1,
    });
    const owner = Symbol();
    const closing = docs().prepareWindowClose(chooseDocumentClose, owner);
    await vi.waitFor(() => expect(useClosePrompt.getState().request).toBeDefined(), { interval: 1 });
    docs().abortWindowClose(Symbol());
    docs().cancelWindowClose(Symbol());
    expect(docs().windowClosing).toBe(true);
    if (reply === "lost release") {
      resume();
      await transfer;
    }
    docs().abortWindowClose(owner);
    expect(await closing).toBe(false);
    expect(docs().windowClosing).toBe(false);
    expect(docs().find(key)?.text).toBe("unapproved");
    docs().edit(key, "resumed");
    if (reply !== "lost release") {
      expect(docs().closingDocs[id]).toBe(true);
      docs().edit(note, "no lease");
      resume();
    }
    expect(await transfer).toBe(false);
    await docs().settled();
    expect(open).toHaveBeenCalledTimes(native ? 1 : 0);
    expect(docs().find(key)?.text).toBe("resumed");
    expect(docs().find(note)).toMatchObject({ id, text: "latest" });
    expect(docs().closingDocs).toEqual({});
    if (reply === "late acceptance") {
      expect(docs().find(note)?.state).toBe("ReadOnly");
      expect(daemon.count("documents.take")).toBe(0);
      docs().take(note);
      await docs().settled();
    }
    expect(daemon.leases.get(docs().find(note)!.leaseId!)?.window).toBe("main");
    docs().edit(note, "resumed");
    docs().save(note);
    await docs().settled();
    expect(daemon.files.get(keyId(note))?.text).toBe("resumed");
    expect(daemon.files.get(keyId(key))?.text).toBe("disk");
  },
);

test("failed save never closes or drops a recoverable draft", async () => {
  docs().edit(key, "draft");
  daemon.failing.set("documents.save", "documents.conflict");
  expect(await docs().closeSafely(key, "save")).toBe(false);
  expect(docs().find(key)?.text).toBe("draft");
  expect(daemon.count("documents.journal_drop")).toBe(0);
});

test("clean code windows also wait for a successful lease release", async () => {
  daemon.failing.set("documents.release", "internal");
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(docs().find(key)?.text).toBe("disk");
});
test("an untouched code document whose claim failed can close safely", async () => {
  const missing = { ...key, path: "missing.ts" };
  daemon.failing.set("documents.claim", "files.not_found");
  docs().open(missing, { kind: "code" });
  await docs().settled();
  expect(docs().find(missing)?.state).toBe("Loading");
  expect(await docs().prepareWindowClose()).toBe(true);
  expect(daemon.count("documents.save")).toBe(0);
});
test("code journaling never becomes a one-second autosave", async () => {
  vi.useFakeTimers();
  try {
    docs().edit(key, "manual only");
    await vi.advanceTimersByTimeAsync(1500);
    await docs().settled();
    expect(daemon.count("documents.journal")).toBe(1);
    expect(daemon.count("documents.save")).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("a lost lease cannot keep over or discard the new owner's shared local journal", async () => {
  docs().edit(key, "old window buffer");
  const leaseId = docs().find(key)!.leaseId!;
  await daemon.call("documents.take", { key, windowId: "other", policy: { kind: "code" } });
  daemon.emit("documents.lease_lost", { key, leaseId });
  await docs().settled();
  expect(docs().find(key)?.state).toBe("ReadOnly");
  const other = {
    kind: "draft" as const,
    seq: docs().find(key)!.editSeq,
    baseRev: docs().find(key)!.diskRev,
    text: "new owner offline draft",
  };
  await journal.put(key, other);
  expect(await docs().closeSafely(key, "keep")).toBe(false);
  expect(await journal.get(key)).toEqual(other);
  expect(await docs().closeSafely(key, "discard")).toBe(true);
  expect(await journal.get(key)).toEqual(other);
});

test("a lease transfer during the keep acknowledgement leaves the old buffer open", async () => {
  docs().edit(key, "old buffer");
  const oldLease = docs().find(key)!.leaseId!;
  const call = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.journal_read") {
      await call("documents.take", { key, windowId: "new owner", policy: { kind: "code" } });
      daemon.emit("documents.lease_lost", { key, leaseId: oldLease });
      await docs().settled();
    }
    return reply;
  });
  expect(await docs().closeSafely(key, "keep")).toBe(false);
  expect(docs().find(key)?.text).toBe("old buffer");
});

test("a pending claim cannot redirect a discard to a different recovery", async () => {
  expect(await docs().closeSafely(key)).toBe(true);
  const baseRev = daemon.files.get(keyId(key))!.rev;
  daemon.journals.set(keyId(key), { origin: "previous", seq: 3, text: "first", baseRev });
  docs().open(key, { kind: "code" });
  await docs().settled();
  const before = docs().find(key)!;
  expect(before.recovery?.text).toBe("first");
  const other = await daemon.call("documents.take", { key, policy: { kind: "code" }, windowId: "other" });
  const leaseId = other.leaseId!;
  await daemon.call("documents.journal_drop", { key, leaseId, uptoSeq: 3, origin: "previous" });
  await daemon.call("documents.journal", { leaseId, baseRev, seq: 4, text: "replacement" });
  await daemon.call("documents.release", { leaseId });
  daemon.emit("documents.lease_lost", { key, leaseId: before.leaseId! });
  expect(await docs().closeSafely(key, "discardAll")).toBe(false);
  expect(docs().find(key)?.recovery?.text).toBe("replacement");
  expect(daemon.journals.get(keyId(key))?.text).toBe("replacement");
  expect(daemon.count("documents.journal_drop")).toBe(1);
  expect(await docs().closeSafely(key, "discardAll")).toBe(true);
});

test.each(["primary", "secondary"])("window close refuses a changed %s draft under the same lease", async (which) => {
  expect(await docs().closeSafely(key)).toBe(true);
  const baseRev = daemon.files.get(keyId(key))!.rev;
  const seq = which === "primary" ? 3 : 1;
  await journal.put(key, { kind: "draft", seq: 2, baseRev, text: "local" });
  daemon.journals.set(keyId(key), { origin: "previous", seq, text: "first", baseRev });
  docs().open(key, { kind: "code" });
  await docs().settled();
  const before = docs().find(key)!;
  const closed = await docs().prepareWindowClose(async () => {
    const next = { origin: "replacement", seq, text: "later draft", baseRev };
    daemon.journals.set(keyId(key), next);
    docs().dispatch(before.id, {
      type: "claimed",
      claimed: {
        key,
        leaseId: before.leaseId!,
        journalOrigin: before.journalOrigin,
        journal: { ...next, deferred: false },
        rev: baseRev,
        text: "disk",
        eol: "lf",
        bom: false,
        readOnly: null,
      },
    });
    return { [before.id]: "discardAll" };
  });
  expect(closed).toBe(false);
  expect(daemon.count("documents.journal_drop")).toBe(0);
  expect(daemon.journals.get(keyId(key))?.text).toBe("later draft");
  expect(await journal.get(key)).toMatchObject({ text: "local" });
});

test.each(["save", "keep", "discard"] as const)("an old %s choice cannot act on a later edit", async (choice) => {
  docs().edit(key, "seen in the dialog");
  const shown = docs().find(key)!;
  docs().edit(key, "not approved");
  expect(await docs().closeSafely(key, choice, shown)).toBe(false);
  expect(docs().find(key)?.text).toBe("not approved");
  expect(daemon.count("documents.save")).toBe(0);
  expect(daemon.count("documents.journal_drop")).toBe(0);
  expect(daemon.count("documents.journal")).toBe(0);
});

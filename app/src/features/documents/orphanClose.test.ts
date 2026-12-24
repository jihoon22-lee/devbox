import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { durableClose } from "./durableClose";
import { journalWriter } from "./journalWriter";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "vault", path: "note.md" };
const code = { root: "project:p", path: "a.ts" };
const docs = () => useDocuments.getState();
let daemon: FakeDocumentsDaemon;
let journal: OfflineJournal;
let stop: () => void;
let id: string;
beforeEach(async () => {
  vi.useFakeTimers();
  daemon = new FakeDocumentsDaemon();
  journal = memoryJournal();
  daemon.write(key, "disk");
  stop = docs().connect(daemon, { journal, windowId: "main" });
  id = docs().open(key, { kind: "note" });
  await docs().settled();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
});
function remove() {
  daemon.files.delete(keyId(key));
  daemon.emit("documents.changed", { key, rev: null });
  expect(docs().find(key)?.state).toBe("Orphaned");
}

test("quit never recreates a deleted, unedited note or asks to save it", async () => {
  remove();
  const prompt = vi.fn();
  expect(await docs().prepareWindowClose(prompt)).toBe(true);
  expect(prompt).not.toHaveBeenCalled();
  expect(daemon.count("documents.save")).toBe(0);
  expect(daemon.files.has(keyId(key))).toBe(false);
  expect(daemon.leases.size).toBe(0);
});

test("a deleted note with edits blocks quit without an explicit choice", async () => {
  docs().edit(key, "draft");
  remove();
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(await docs().prepareWindowClose(async () => undefined)).toBe(false);
  await vi.advanceTimersByTimeAsync(1200);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "draft" });
  expect(docs().windowClosing).toBe(false);
});

test("an explicit recreation saves the latest draft only if the file is absent", async () => {
  remove();
  docs().edit(key, "replacement");
  const choose = vi.fn(async () => ({ [id]: "save" as const }));
  expect(await docs().prepareWindowClose(choose)).toBe(true);
  expect(choose).toHaveBeenCalledWith([expect.objectContaining({ id })], expect.any(AbortSignal));
  expect(daemon.of("documents.save")).toEqual([expect.objectContaining({ text: "replacement", expect: "absent" })]);
  expect(daemon.files.get(keyId(key))?.text).toBe("replacement");
});

test("a save decision for code does not authorize recreation of a deleted note", async () => {
  daemon.write(code, "disk");
  const codeId = docs().open(code, { kind: "code" });
  await docs().settled();
  docs().edit(code, "code draft");
  docs().edit(key, "note draft");
  remove();
  expect(await docs().prepareWindowClose(async () => ({ [codeId]: "save" }))).toBe(false);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(code)?.text).toBe("code draft");
  expect(docs().find(key)?.text).toBe("note draft");
});

test("keep acknowledges the same draft journaled just before external deletion", async () => {
  docs().edit(key, "draft");
  await vi.advanceTimersByTimeAsync(350);
  await docs().settled();
  expect(daemon.journals.get(keyId(key))?.baseRev).toEqual(docs().find(key)?.diskRev);
  remove();
  expect(await docs().prepareWindowClose(async () => ({ [id]: "keep" }))).toBe(true);
  expect(daemon.count("documents.save")).toBe(0);
  docs().cancelWindowClose();
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Recovering", recovery: { text: "draft" } });
});

test("offline keep stores a recoverable draft and writes no file", async () => {
  docs().edit(key, "offline");
  remove();
  daemon.disconnect();
  expect(await docs().prepareWindowClose(async () => ({ [id]: "keep" }))).toBe(true);
  expect(await journal.get(key)).toMatchObject({ kind: "draft", text: "offline" });
  expect(daemon.count("documents.save")).toBe(0);
});

test("offline keep stores the only copy of a file saved and then deleted", async () => {
  daemon.write(code, "disk");
  const file = docs().open(code, { kind: "code" });
  await docs().settled();
  docs().edit(code, "saved");
  docs().save(code);
  await docs().settled();
  daemon.files.delete(keyId(code));
  daemon.emit("documents.changed", { key: code, rev: null });
  expect(docs().find(code)?.state).toBe("Orphaned");
  daemon.disconnect();
  expect(await docs().prepareWindowClose(async () => ({ [file]: "keep" }))).toBe(true);
  expect(await journal.get(code)).toMatchObject({ kind: "draft", text: "saved" });
});

test("discard needs an acknowledgement and removes only the draft", async () => {
  docs().edit(key, "discard");
  remove();
  await vi.advanceTimersByTimeAsync(350);
  await docs().settled();
  expect(daemon.journals.has(keyId(key))).toBe(true);
  daemon.failing.set("documents.journal_drop", "internal");
  expect(await docs().prepareWindowClose(async () => ({ [id]: "discard" }))).toBe(false);
  expect(docs().find(key)?.text).toBe("discard");
  daemon.failing.clear();
  expect(await docs().prepareWindowClose(async () => ({ [id]: "discard" }))).toBe(true);
  expect(daemon.journals.has(keyId(key))).toBe(false);
  expect(await journal.get(key)).toBeUndefined();
  expect(daemon.count("documents.save")).toBe(0);
});

test("the recreated file and our draft survive a change while choosing", async () => {
  docs().edit(key, "draft");
  remove();
  const closed = await docs().prepareWindowClose(async () => {
    const rev = daemon.write(key, "another change");
    daemon.emit("documents.changed", { key, rev });
    return { [id]: "discard" };
  });
  expect(closed).toBe(false);
  expect(daemon.count("documents.journal_drop")).toBe(0);
  expect(daemon.files.get(keyId(key))?.text).toBe("another change");
  expect(docs().find(key)).toMatchObject({ state: "Conflict", text: "draft" });
});

test("failed recreation needs a new choice rather than autosaving on the next close", async () => {
  docs().edit(key, "draft");
  remove();
  daemon.failing.set("documents.save", "documents.too_large");
  expect(await docs().prepareWindowClose(async () => ({ [id]: "save" }))).toBe(false);
  daemon.failing.clear();
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "draft" });
  expect(daemon.count("documents.save")).toBe(1);
});

test("a pending save retry cannot recreate a deleted file on reconnect", async () => {
  docs().edit(key, "draft");
  daemon.failing.set("documents.save", "internal");
  docs().save(key);
  await docs().settled();
  expect(docs().find(key)?.retry).toBe(true);
  remove();
  daemon.failing.clear();
  daemon.disconnect();
  daemon.reconnect();
  await docs().settled();
  expect(daemon.files.has(keyId(key))).toBe(false);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "draft" });
});

async function transferLease() {
  const leaseId = docs().find(key)!.leaseId!;
  const owner = await daemon.call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
  daemon.emit("documents.lease_lost", { key, leaseId });
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "ReadOnly", readOnly: { reason: "leased_elsewhere" } });
  return owner.leaseId!;
}

test.each(["after transfer", "during transfer"])(
  "a deletion %s does not turn an old file into a new draft",
  async (when) => {
    if (when === "after transfer") await transferLease();
    daemon.files.delete(keyId(key));
    if (when === "during transfer") await transferLease();
    else daemon.emit("documents.changed", { key, rev: null });
    await docs().settled();
    expect(docs().find(key)).toMatchObject({ state: "ReadOnly", text: "disk" });
    docs().take(key);
    await docs().settled();
    expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "disk" });
    docs().edit(key, "draft");
    await vi.advanceTimersByTimeAsync(1200);
    expect(await docs().prepareWindowClose()).toBe(false);
    expect(daemon.count("documents.save")).toBe(0);
    expect(daemon.files.has(keyId(key))).toBe(false);
  },
);

test("a delayed creation notification must not clear deletion before a successful disk read", async () => {
  remove();
  const rev = daemon.write(key, "temporary");
  daemon.files.delete(keyId(key));
  daemon.emit("documents.changed", { key, rev });
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "disk" });
  docs().edit(key, "draft");
  await vi.advanceTimersByTimeAsync(1200);
  expect(daemon.count("documents.save")).toBe(0);
});

test("taking an edited orphan back from another window still requires a recreation choice", async () => {
  docs().edit(key, "my draft");
  remove();
  await transferLease();
  docs().take(key);
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "my draft", diskRev: null });
  await vi.advanceTimersByTimeAsync(1200);
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(daemon.count("documents.save")).toBe(0);
});

test.each(["take", "reconnect"])(
  "an orphan with edits compares against a newly present file after %s",
  async (mode) => {
    docs().edit(key, "my draft");
    remove();
    if (mode === "take") await transferLease();
    else daemon.disconnect();
    const rev = daemon.write(key, "new version");
    if (mode === "take") docs().take(key);
    else daemon.reconnect();
    await docs().settled();
    expect(docs().find(key)).toMatchObject({
      state: "Conflict",
      text: "my draft",
      conflictRev: rev,
      disk: { rev, text: "new version" },
    });
    expect(await docs().prepareWindowClose()).toBe(false);
    expect(daemon.count("documents.save")).toBe(0);
  },
);

test("reconnecting an unedited orphan reloads a reappearing file", async () => {
  remove();
  daemon.disconnect();
  const rev = daemon.write(key, "new version");
  daemon.reconnect();
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Clean", text: "new version", diskRev: rev });
  expect(daemon.count("documents.save")).toBe(0);
});

test("keeping my orphan over another window's journal is not permission to recreate it", async () => {
  docs().edit(key, "my draft");
  remove();
  const leaseId = await transferLease();
  await daemon.call("documents.journal", { leaseId, seq: 8, baseRev: null, text: "their draft" });
  docs().take(key);
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Recovering", text: "my draft", recovery: { text: "their draft" } });
  docs().discard(key);
  await vi.advanceTimersByTimeAsync(1200);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "my draft" });
  expect(daemon.count("documents.save")).toBe(0);
});

test("a new draft without a disk revision still autosaves after a lease transfer", async () => {
  docs().close(key);
  await docs().settled();
  daemon.files.delete(keyId(key));
  docs().open(key, { kind: "note" });
  await docs().settled();
  docs().edit(key, "new draft");
  await transferLease();
  docs().take(key);
  await docs().settled();
  await vi.advanceTimersByTimeAsync(1200);
  expect(daemon.files.get(keyId(key))?.text).toBe("new draft");
});

test.each(["mine", "theirs"])(
  "taking a deleted note back checks the disk after choosing %s in recovery",
  async (choice) => {
    docs().edit(key, "my draft");
    remove();
    const leaseId = await transferLease();
    const rev = daemon.write(key, "new disk");
    await daemon.call("documents.journal", { leaseId, seq: 8, baseRev: rev, text: "their draft" });
    docs().take(key);
    await docs().settled();
    expect(docs().find(key)?.state).toBe("Recovering");
    if (choice === "mine") docs().discard(key);
    else docs().restore(key);
    await docs().settled();
    expect(docs().find(key)).toMatchObject({
      state: "Conflict",
      text: choice === "mine" ? "my draft" : "their draft",
      conflictRev: rev,
      disk: { rev, text: "new disk" },
    });
    expect(daemon.count("documents.save")).toBe(0);
  },
);

test.each([
  ["reclaimed", "restore"],
  ["reclaimed", "discard"],
  ["first lease", "restore"],
  ["first lease", "discard"],
  ["while comparing", "restore"],
  ["while comparing", "discard"],
] as const)("a deleted note requires explicit recreation after %s and %s", async (when, choice) => {
  docs().edit(key, "a");
  docs().edit(key, "aa");
  await vi.advanceTimersByTimeAsync(300);
  await docs().settled();
  docs().save(key);
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Clean", journalSeq: 2 });
  const leaseId = await transferLease();
  if (when === "first lease") {
    docs().close(key);
    await docs().settled();
    id = docs().open(key, { kind: "note" });
    await docs().settled();
    expect(docs().find(key)?.state).toBe("ReadOnly");
  }
  const erase = async () => {
    daemon.files.delete(keyId(key));
    daemon.emit("documents.changed", { key, rev: null });
    await docs().settled();
  };
  if (when !== "while comparing") await erase();
  await daemon.call("documents.journal", { leaseId, seq: 1, baseRev: null, text: "other draft" });
  await daemon.call("documents.release", { leaseId });
  docs().take(key);
  await docs().settled();
  if (when === "while comparing") await erase();
  expect(docs().find(key)).toMatchObject({ state: "Recovering", recovery: { text: "other draft" } });
  if (choice === "restore") docs().restore(key);
  else {
    docs().discard(key);
    expect(docs().find(key)?.text).toBe("aa");
    docs().edit(key, "my replacement");
  }
  await vi.advanceTimersByTimeAsync(1200);
  await docs().settled();
  const text = choice === "restore" ? "other draft" : "my replacement";
  expect(daemon.files.has(keyId(key))).toBe(false);
  expect(daemon.count("documents.save")).toBe(1);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text, diskRev: null });
  expect(await docs().prepareWindowClose()).toBe(false);
  expect(await docs().prepareWindowClose(async () => ({ [id]: "save" }))).toBe(true);
  expect(daemon.of("documents.save").at(-1)).toMatchObject({ text, expect: "absent" });
});

test.each([
  ["reopen", "restore"],
  ["reopen", "discard"],
  ["first lease", "restore"],
  ["first lease", "discard"],
  ["offline", "restore"],
  ["offline", "discard"],
] as const)("an old draft base proves deletion on %s before %s", async (mode, choice) => {
  const baseRev = docs().find(key)!.diskRev;
  if (mode === "first lease") {
    expect(await docs().closeSafely(key)).toBe(true);
    const other = await daemon.call("documents.claim", { key, policy: { kind: "note" }, windowId: "other" });
    const leaseId = other.leaseId!;
    await daemon.call("documents.journal", { leaseId, seq: 1, baseRev, text: "draft" });
    daemon.files.delete(keyId(key));
    id = docs().open(key, { kind: "note" });
    await docs().settled();
    expect(docs().find(key)).toMatchObject({ state: "ReadOnly", diskRev: null });
    await daemon.call("documents.release", { leaseId });
    docs().take(key);
  } else {
    if (mode === "offline") daemon.disconnect();
    docs().edit(key, "draft");
    await vi.advanceTimersByTimeAsync(300);
    await docs().settled();
    if (mode === "offline") {
      expect(await journal.get(key)).toMatchObject({ kind: "draft", baseRev });
      stop();
      daemon.files.delete(keyId(key));
      daemon.reconnect();
      stop = docs().connect(daemon, { journal, windowId: "reopened" });
      docs().open(key, { kind: "note" });
    } else {
      remove();
      expect(await docs().prepareWindowClose(async () => ({ [id]: "keep" }))).toBe(true);
      docs().cancelWindowClose();
    }
  }
  await docs().settled();
  const recovered = docs().find(key)!;
  expect(recovered).toMatchObject({ state: "Recovering", diskRev: null, recovery: { baseRev, text: "draft" } });
  if (choice === "restore") docs().restore(key);
  else {
    docs().discard(key);
    docs().edit(key, "replacement");
  }
  await vi.advanceTimersByTimeAsync(1200);
  await docs().settled();
  expect(daemon.files.has(keyId(key))).toBe(false);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(key)?.state).toBe("Orphaned");
  expect(await docs().prepareWindowClose(async () => ({ [recovered.id]: "save" }))).toBe(true);
  expect(daemon.of("documents.save")).toEqual([
    expect.objectContaining({ text: choice === "restore" ? "draft" : "replacement", expect: "absent" }),
  ]);
});

test("taking a formerly new note back respects a newer draft's disk base", async () => {
  expect(await docs().closeSafely(key)).toBe(true);
  daemon.files.delete(keyId(key));
  docs().open(key, { kind: "note" });
  await docs().settled();
  const leaseId = await transferLease();
  const baseRev = daemon.write(key, "created elsewhere");
  await daemon.call("documents.journal", { leaseId, seq: 1, baseRev, text: "other draft" });
  daemon.files.delete(keyId(key));
  docs().take(key);
  await docs().settled();
  expect(docs().find(key)?.state).toBe("Recovering");
  docs().restore(key);
  await vi.advanceTimersByTimeAsync(1200);
  expect(daemon.count("documents.save")).toBe(0);
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "other draft" });
});

test.each(["journal", "keep", "offline"])(
  "preserving an orphan via %s retains deletion evidence across another reopen",
  async (mode) => {
    docs().edit(key, "before deletion");
    await vi.advanceTimersByTimeAsync(300);
    await docs().settled();
    remove();
    expect(await docs().prepareWindowClose(async () => ({ [id]: "keep" }))).toBe(true);
    docs().cancelWindowClose();
    await docs().settled();
    docs().restore(key);
    await docs().settled();
    expect(docs().find(key)?.state).toBe("Orphaned");
    docs().edit(key, "still deleted");
    if (mode === "offline") daemon.disconnect();
    if (mode !== "keep") await vi.advanceTimersByTimeAsync(300);
    await docs().settled();
    const reopened = docs().find(key)!;
    expect(await docs().prepareWindowClose(async () => ({ [reopened.id]: "keep" }))).toBe(true);
    if (mode === "offline") daemon.reconnect();
    docs().cancelWindowClose();
    await docs().settled();
    expect(docs().find(key)?.recovery?.text).toBe("still deleted");
    docs().restore(key);
    await vi.advanceTimersByTimeAsync(1200);
    await docs().settled();
    expect(daemon.count("documents.save")).toBe(0);
    expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "still deleted" });
  },
);

test.each(["reopen", "take"])("an intentionally empty note survives deletion and %s", async (how) => {
  if (how === "take") {
    const baseRev = docs().find(key)!.diskRev;
    const leaseId = await transferLease();
    await daemon.call("documents.journal", { leaseId, seq: 1, baseRev, text: "" });
    daemon.files.delete(keyId(key));
    await daemon.call("documents.release", { leaseId });
    docs().take(key);
  } else {
    docs().edit(key, "");
    await vi.advanceTimersByTimeAsync(300);
    await docs().settled();
    remove();
    expect(await docs().prepareWindowClose(async () => ({ [id]: "keep" }))).toBe(true);
    docs().cancelWindowClose();
  }
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Recovering", recovery: { text: "" } });
  docs().edit(key, "must not replace");
  await vi.advanceTimersByTimeAsync(1200);
  expect(daemon.journals.get(keyId(key))?.text).toBe("");
  docs().restore(key);
  await vi.advanceTimersByTimeAsync(1200);
  await docs().settled();
  expect(docs().find(key)).toMatchObject({ state: "Orphaned", text: "" });
  expect(daemon.count("documents.save")).toBe(0);
});

/** a.ts typed into and saved, then deleted outside. */
async function codeSavedThenDeleted() {
  daemon.write(code, "disk");
  docs().open(code, { kind: "code" });
  await docs().settled();
  docs().edit(code, "typed");
  docs().save(code);
  await docs().settled();
  removeCode();
}
function removeCode() {
  daemon.files.delete(keyId(code));
  daemon.emit("documents.changed", { key: code, rev: null });
  expect(docs().find(code)?.state).toBe("Orphaned");
}
/** [초안 유지] stored the draft, but the lease could not be given back. */
async function keepThatCannotClose() {
  daemon.failing.set("documents.release", "internal");
  expect(await docs().closeSafely(code, "keep")).toBe(false);
  daemon.failing.clear();
}

test("a text merged by hand after a kept draft was saved is still asked about", async () => {
  await codeSavedThenDeleted();
  await keepThatCannotClose();
  docs().save(code);
  await docs().settled();
  removeCode();
  daemon.write(code, "theirs");
  docs().save(code);
  await docs().settled();
  docs().resolve(code, "merged", "merged by hand");
  await docs().settled();
  const choose = vi.fn(async () => undefined);
  expect(await docs().prepareWindowClose(choose)).toBe(false);
  expect(choose).toHaveBeenCalled();
  expect(docs().find(code)?.text).toBe("merged by hand");
});

test("[초안 유지] works again after a discard that could not close", async () => {
  await codeSavedThenDeleted();
  await keepThatCannotClose();
  daemon.failing.set("documents.release", "internal");
  expect(await docs().closeSafely(code, "discard")).toBe(false);
  daemon.failing.clear();
  expect(await docs().closeSafely(code, "keep")).toBe(true);
  expect(daemon.journals.get(keyId(code))?.text).toBe("typed");
});

test("a draft kept while the daemon is away records its number, so a later discard covers it", async () => {
  await codeSavedThenDeleted();
  const doc = docs().find(code)!;
  let sent: number | undefined;
  const own = durableClose(daemon, journal, journalWriter(journal), (_doc, seq) => {
    sent = seq;
  });
  daemon.state = "reconnecting";
  expect(await own.keep(doc)).toBe(true);
  daemon.state = "ready";
  expect(await own.discard({ ...doc, submitted: sent === undefined ? undefined : { seq: sent } })).toBe(true);
  expect((await journal.get(code))?.kind).not.toBe("draft");
});

test("[초안 유지] stores no empty draft for a deleted file", async () => {
  daemon.write(code, "");
  docs().open(code, { kind: "code" });
  await docs().settled();
  removeCode();
  expect(await docs().closeSafely(code, "keep")).toBe(true);
  expect(daemon.journals.get(keyId(code))).toBeUndefined();
});

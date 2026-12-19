import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useToasts } from "../../ui";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { openPopout } from "../terminal/popout";
import { noteKey } from "./notePaths";
import { openNotePopout } from "./openNoteWindow";
import { useNoteSelection } from "./selection";

vi.mock("../terminal/popout", () => ({ openPopout: vi.fn() }));

const path = "work/a.md";
const key = noteKey(path);
const docs = () => useDocuments.getState();
const doc = () => docs().find(key);
const selection = () => useNoteSelection.getState();
const popout = vi.mocked(openPopout);
let daemon: FakeDocumentsDaemon;
let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  popout.mockReset().mockResolvedValue();
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, "disk");
  stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "main" });
  selection().select(path);
});
afterEach(() => {
  stop();
  for (const toast of useToasts.getState().items) useToasts.getState().dismiss(toast.id);
  selection().select(undefined);
  vi.useRealTimers();
});

async function open() {
  docs().open(key, { kind: "note" });
  await docs().settled();
}

function pauseNative() {
  let resume!: () => void;
  popout.mockReturnValueOnce(
    new Promise<void>((resolve) => {
      resume = resolve;
    }),
  );
  return resume;
}

function pauseReply(target: string) {
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const call = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === target) await wait;
    return reply;
  });
  return resume;
}

test("a clean note opens on the release reply, without advancing a timer", async () => {
  await open();
  const leaseId = doc()?.leaseId;
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  expect(popout).toHaveBeenCalledTimes(1);
  await handingOff;
  expect(popout).toHaveBeenCalledWith("note", path);
  expect(daemon.of("documents.release")).toEqual([{ leaseId }]);
  expect(daemon.count("documents.save")).toBe(0);
  expect(doc()).toBeUndefined();
  expect(selection().path).toBeUndefined();
});

test("the dirty editor stays locked and selected through save and release ACK, even on repeated clicks", async () => {
  await open();
  docs().edit(key, "latest");
  const id = doc()!.id;
  const resume = pauseReply("documents.release");
  const first = openNotePopout(path);
  const second = openNotePopout(path);
  // Even after a renewal interval has elapsed, a release is still pending.
  await vi.advanceTimersByTimeAsync(20_100);
  const waiting = {
    opened: popout.mock.calls.length,
    doc: doc(),
    selected: selection().path,
    locked: docs().closingDocs[id],
    leases: daemon.leases.size,
  };
  resume();
  await Promise.all([first, second]);
  expect(waiting).toMatchObject({ opened: 0, doc: { id, text: "latest" }, selected: path, locked: true, leases: 0 });
  expect(daemon.of("documents.save")).toEqual([expect.objectContaining({ seq: 1, text: "latest" })]);
  expect(daemon.count("documents.release")).toBe(1);
  expect(popout).toHaveBeenCalledTimes(1);
  expect(doc()).toBeUndefined();
  expect(selection().path).toBeUndefined();
});

test.each(["Clean", "Dirty"])(
  "failed release leaves the %s editor in place and explains the failure",
  async (state) => {
    await open();
    if (state === "Dirty") docs().edit(key, "draft");
    const { id, text, leaseId } = doc()!;
    daemon.failing.set("documents.release", "internal");
    await openNotePopout(path);
    expect(popout).not.toHaveBeenCalled();
    expect(doc()).toMatchObject({ id, text, leaseId });
    expect(selection().path).toBe(path);
    expect(docs().closingDocs).toEqual({});
    expect(useToasts.getState().items.at(-1)?.title).toContain("편집권");
    docs().edit(key, "still editable");
    expect(doc()?.text).toBe("still editable");
  },
);

test("a failed popout reclaims the same editor and keeps the saved text", async () => {
  await open();
  const id = doc()!.id;
  docs().edit(key, "saved before handoff");
  popout.mockRejectedValueOnce(new Error("blocked"));
  await openNotePopout(path);
  await docs().settled();
  expect(doc()).toMatchObject({ id, text: "saved before handoff", state: "Clean" });
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
  expect(selection().path).toBe(path);
  expect(useToasts.getState().items.at(-1)?.tone).toBe("danger");
});

test("a pending older save must be followed by an ACK for the exact current edit", async () => {
  await open();
  const resume = pauseReply("documents.save");
  docs().edit(key, "first");
  docs().save(key);
  docs().edit(key, "second");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  expect(daemon.count("documents.release")).toBe(0);
  resume();
  await handingOff;
  expect(daemon.of("documents.save").map(({ text }) => text)).toEqual(["first", "second"]);
  expect(daemon.files.get(keyId(key))?.text).toBe("second");
  expect(popout).toHaveBeenCalledTimes(1);
});

test("an offline channel does not count as release confirmation", async () => {
  await open();
  daemon.disconnect();
  await openNotePopout(path);
  expect(popout).not.toHaveBeenCalled();
  expect(doc()?.text).toBe("disk");
  expect(selection().path).toBe(path);
});

test("an unrelated note with a delayed claim cannot hold up a clean handoff", async () => {
  await open();
  const resume = pauseReply("documents.claim");
  docs().open(noteKey("other.md"), { kind: "note" });
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const opened = popout.mock.calls.length;
  resume();
  await handingOff;
  expect(opened).toBe(1);
});

test("a refused save leaves the current draft and its journal timer alone", async () => {
  await open();
  docs().edit(key, "must survive");
  daemon.failing.set("documents.save", "documents.too_large");
  await openNotePopout(path);
  expect(daemon.count("documents.release")).toBe(0);
  expect(popout).not.toHaveBeenCalled();
  expect(doc()).toMatchObject({ state: "Dirty", text: "must survive" });
  await vi.advanceTimersByTimeAsync(300);
  expect(daemon.journals.get(keyId(key))?.text).toBe("must survive");
});

test("an external copy with the same text after a rejected save is not our save ACK", async () => {
  await open();
  docs().edit(key, "same");
  daemon.write(key, "same");
  await openNotePopout(path);
  expect(daemon.count("documents.release")).toBe(0);
  expect(popout).not.toHaveBeenCalled();
  expect(doc()?.text).toBe("same");
});

test.each(["move", "delete", "disconnect", "dispose", "take"])(
  "a %s during release cancels the request",
  async (action) => {
    await open();
    const id = doc()!.id;
    const leaseId = doc()!.leaseId!;
    docs().edit(key, "new");
    const resume = pauseReply("documents.release");
    const handingOff = openNotePopout(path);
    await vi.advanceTimersByTimeAsync(0);
    expect(daemon.count("documents.release")).toBe(1);
    if (action === "move") daemon.move(key, noteKey("renamed.md"));
    if (action === "delete") {
      daemon.files.delete(keyId(key));
      daemon.emit("documents.changed", { key, rev: null });
    }
    if (action === "disconnect") {
      daemon.disconnect();
      daemon.reconnect();
    }
    if (action === "dispose") {
      stop();
      stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "next" });
      await open();
      docs().edit(key, "new session");
    }
    if (action === "take") {
      await daemon.call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
      daemon.emit("documents.lease_lost", { key, leaseId });
    }
    resume();
    await handingOff;
    await docs().settled();
    expect(popout).not.toHaveBeenCalled();
    if (action === "dispose") expect(doc()?.text).toBe("new session");
    else if (action === "take") expect(doc()?.state).toBe("ReadOnly");
    else {
      const current = docs().docs[id]!;
      expect(current.text).toBe("new");
      expect(daemon.leases.has(current.leaseId!)).toBe(true);
      if (action === "move") expect(current.key.path).toBe("renamed.md");
      if (action === "delete") {
        expect(current.state).toBe("Orphaned");
        expect(daemon.files.has(keyId(key))).toBe(false);
      }
    }
  },
);

test("a later selection is never cleared by a delayed success", async () => {
  await open();
  docs().edit(key, "draft");
  const resume = pauseReply("documents.release");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  selection().select("other.md");
  resume();
  await handingOff;
  expect(popout).toHaveBeenCalledTimes(1);
  expect(selection().path).toBe("other.md");
});

test("an unfinished claim cannot close the editor or leave an untracked lease", async () => {
  const resume = pauseReply("documents.claim");
  docs().open(key, { kind: "note" });
  await vi.advanceTimersByTimeAsync(0);
  const handingOff = openNotePopout(path);
  resume();
  await handingOff;
  await docs().settled();
  expect(popout).not.toHaveBeenCalled();
  expect(doc()?.text).toBe("disk");
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test("an existing read-only note opens without taking or releasing the other window's lease", async () => {
  const { leaseId } = await daemon.call("documents.claim", { key, policy: { kind: "note" }, windowId: "other" });
  await open();
  await openNotePopout(path);
  expect(popout).toHaveBeenCalledTimes(1);
  expect(daemon.count("documents.take")).toBe(0);
  expect(daemon.count("documents.release")).toBe(0);
  expect(daemon.leases.has(leaseId!)).toBe(true);
});

test("a hidden recovery in a read-only note cannot be abandoned", async () => {
  const baseRev = daemon.files.get(keyId(key))!.rev;
  daemon.journals.set(keyId(key), { baseRev, text: "unresolved", seq: 1 });
  await open();
  const leaseId = doc()!.leaseId!;
  await daemon.call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
  daemon.emit("documents.lease_lost", { key, leaseId });
  await docs().settled();
  expect(doc()?.state).toBe("ReadOnly");
  await openNotePopout(path);
  expect(popout).not.toHaveBeenCalled();
  expect(doc()?.recovery?.text).toBe("unresolved");
});

test("a window close blocks even a handoff without an open editor", async () => {
  expect(await docs().prepareWindowClose()).toBe(true);
  await openNotePopout(path);
  expect(popout).not.toHaveBeenCalled();
});

test("a lost release reply never opens a popout or leaves the old lease attached to the editor", async () => {
  await open();
  const id = doc()!.id;
  const call = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.release") throw new Error("lost reply");
    return reply;
  });
  await openNotePopout(path);
  await docs().settled();
  expect(popout).not.toHaveBeenCalled();
  expect(doc()).toMatchObject({ id, text: "disk" });
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test("a reselected note remains in the same editor when the release completes", async () => {
  await open();
  const id = doc()!.id;
  const resume = pauseReply("documents.release");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  selection().select("other.md");
  selection().select(path);
  resume();
  await handingOff;
  await docs().settled();
  expect(popout).not.toHaveBeenCalled();
  expect(selection().path).toBe(path);
  expect(doc()?.id).toBe(id);
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test("window shutdown started while releasing does not create a new popout", async () => {
  await open();
  const resume = pauseReply("documents.release");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const closing = docs().prepareWindowClose();
  await vi.advanceTimersByTimeAsync(0);
  resume();
  await Promise.all([handingOff, closing]);
  expect(popout).not.toHaveBeenCalled();
  docs().cancelWindowClose();
  await docs().settled();
  expect(doc()?.text).toBe("disk");
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test.each(["move", "delete", "take"])("a %s during save cannot release the changed target", async (action) => {
  await open();
  const { id, leaseId } = doc()!;
  docs().edit(key, "saved text");
  const resume = pauseReply("documents.save");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  expect(daemon.count("documents.save")).toBe(1);
  if (action === "move") daemon.move(key, noteKey("moved.md"));
  if (action === "delete") {
    daemon.files.delete(keyId(key));
    daemon.emit("documents.changed", { key, rev: null });
  }
  if (action === "take") {
    await daemon.call("documents.take", { key, policy: { kind: "note" }, windowId: "other" });
    daemon.emit("documents.lease_lost", { key, leaseId: leaseId! });
  }
  resume();
  await handingOff;
  await docs().settled();
  expect(popout).not.toHaveBeenCalled();
  expect(daemon.count("documents.release")).toBe(0);
  expect(docs().docs[id]?.text).toBe("saved text");
  if (action === "delete") expect(doc()?.state).toBe("Orphaned");
});

test("a rename before handoff saves does not cancel the note's original autosave", async () => {
  await open();
  docs().edit(key, "pending draft");
  const next = noteKey("moved.md");
  const handingOff = openNotePopout(path);
  daemon.move(key, next);
  await handingOff;
  expect(popout).not.toHaveBeenCalled();
  expect(daemon.count("documents.release")).toBe(0);
  expect(docs().find(next)?.text).toBe("pending draft");
  await vi.advanceTimersByTimeAsync(1000);
  await docs().settled();
  expect(daemon.files.get(keyId(next))?.text).toBe("pending draft");
});

test("a take during native creation cannot leave the original window with an untracked lease", async () => {
  const peer = await daemon.call("documents.claim", { key, policy: { kind: "note" }, windowId: "other" });
  await open();
  expect(doc()?.state).toBe("ReadOnly");
  const resume = pauseNative();
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const resumeTake = pauseReply("documents.take");
  docs().take(key);
  docs().dispatch(doc()!.id, { type: "take" });
  resume();
  resumeTake();
  await handingOff;
  await docs().settled();
  expect(daemon.count("documents.take")).toBe(0);
  expect([...daemon.leases.keys()]).toEqual([peer.leaseId]);
  expect(doc()).toBeUndefined();
});

test.each(["main", "peer"])("native rejection keeps the editor locked through the %s claim", async (owner) => {
  await open();
  const id = doc()!.id;
  const call = daemon.call.bind(daemon);
  popout.mockImplementationOnce(async () => {
    if (owner === "peer") await call("documents.claim", { key, policy: { kind: "note" }, windowId: owner });
    throw new Error("blocked");
  });
  const resume = pauseReply("documents.claim");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const locked = !!docs().closingDocs[id];
  docs().edit(key, "prohibited while awaiting claim");
  resume();
  await handingOff;
  await docs().settled();
  expect(locked).toBe(true);
  expect(docs().closingDocs[id]).toBeUndefined();
  expect(doc()).toMatchObject({ id, text: "disk", state: owner === "main" ? "Clean" : "ReadOnly" });
});

test("a failed reclaim stays locked until Ctrl+S confirms the lease and autosave works again", async () => {
  await open();
  const id = doc()!.id;
  daemon.failing.set("documents.claim", "internal");
  popout.mockRejectedValueOnce(new Error("blocked"));
  await openNotePopout(path);
  await docs().settled();
  docs().edit(key, "unconfirmed");
  expect(doc()?.text).toBe("disk");
  daemon.failing.delete("documents.claim");
  docs().save(key);
  docs().save(key);
  await docs().settled();
  expect(daemon.count("documents.claim")).toBe(3);
  expect(doc()?.id).toBe(id);
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
  expect(daemon.count("documents.take")).toBe(0);
  docs().edit(key, "confirmed");
  await vi.advanceTimersByTimeAsync(1000);
  await docs().settled();
  expect(daemon.files.get(keyId(key))?.text).toBe("confirmed");
});

test("a delayed renewal for only another note cannot block the release response", async () => {
  await open();
  const other = noteKey("other.md");
  docs().open(other, { kind: "note" });
  await docs().settled();
  let resumeRelease!: () => void, resumeRenew!: () => void;
  const release = new Promise<void>((resolve) => {
    resumeRelease = resolve;
  });
  const renewal = new Promise<void>((resolve) => {
    resumeRenew = resolve;
  });
  const call = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementation(async (method, params) => {
    const reply = await call(method, params);
    if (method === "documents.release") await release;
    if (method === "documents.renew") await renewal;
    return reply;
  });
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(20_010);
  expect(daemon.of("documents.renew")).toEqual([{ leaseIds: [docs().find(other)?.leaseId] }]);
  resumeRelease();
  await vi.advanceTimersByTimeAsync(0);
  const opened = popout.mock.calls.length;
  resumeRenew();
  await handingOff;
  await docs().settled();
  expect(opened).toBe(1);
});

test("a pending reconnect claim keeps the editor locked after native rejection", async () => {
  await open();
  const id = doc()!.id;
  let rejectNative!: () => void;
  popout.mockImplementationOnce(
    () =>
      new Promise<void>((_, reject) => {
        rejectNative = () => reject(new Error("blocked"));
      }),
  );
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const peer = daemon.call.bind(daemon);
  const resume = pauseReply("documents.claim");
  daemon.disconnect();
  daemon.reconnect();
  await peer("documents.claim", { key, policy: { kind: "note" }, windowId: "peer" });
  await vi.advanceTimersByTimeAsync(0);
  rejectNative();
  await vi.advanceTimersByTimeAsync(0);
  const locked = !!docs().closingDocs[id];
  docs().edit(key, "unconfirmed");
  resume();
  await handingOff;
  await docs().settled();
  expect(locked).toBe(true);
  expect(doc()).toMatchObject({ id, text: "disk", state: "ReadOnly" });
  expect(docs().closingDocs[id]).toBeUndefined();
});

test("an automatic refresh claim cannot outlive its read-only editor during native creation", async () => {
  daemon.readOnlyFiles.set(keyId(key), { reason: "encoding" });
  await open();
  expect(doc()?.state).toBe("ReadOnly");
  const resolveNative = pauseNative();
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  const resume = pauseReply("documents.claim");
  const rev = daemon.write(key, "readable again");
  daemon.emit("documents.changed", { key, rev });
  await vi.advanceTimersByTimeAsync(0);
  resolveNative();
  await vi.advanceTimersByTimeAsync(0);
  resume();
  await handingOff;
  await docs().settled();
  expect(daemon.count("documents.claim")).toBe(2);
  expect(doc()).toMatchObject({ state: "Clean", text: "readable again" });
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test("a disconnect locks the released note without blocking offline edits to another note", async () => {
  await open();
  const other = noteKey("other.md");
  daemon.write(other, "other");
  docs().open(other, { kind: "note" });
  await docs().settled();
  const resume = pauseReply("documents.release");
  const handingOff = openNotePopout(path);
  await vi.advanceTimersByTimeAsync(0);
  daemon.disconnect();
  resume();
  await handingOff;
  docs().edit(key, "unconfirmed");
  docs().edit(other, "offline draft");
  expect(doc()?.text).toBe("disk");
  expect(docs().find(other)?.text).toBe("offline draft");
  daemon.reconnect();
  await docs().settled();
  await vi.advanceTimersByTimeAsync(1000);
  await docs().settled();
  expect(popout).not.toHaveBeenCalled();
  expect(docs().closingDocs).toEqual({});
  expect(daemon.files.get(keyId(other))?.text).toBe("offline draft");
  expect(daemon.leases.has(doc()!.leaseId!)).toBe(true);
});

test.each(["renew", "close", "handoff"])(
  "a stale native result leaves the replacement lease free to %s",
  async (next) => {
    await open();
    const old = doc()!.leaseId;
    const resume = pauseNative();
    const first = openNotePopout(path);
    await vi.advanceTimersByTimeAsync(0);
    expect(popout).toHaveBeenCalledOnce();
    daemon.disconnect();
    daemon.reconnect();
    await docs().settled();
    const replacement = doc()!;
    expect(replacement.leaseId).not.toBe(old);
    if (next === "renew") {
      await vi.advanceTimersByTimeAsync(60_100);
      resume();
      await first;
      expect(daemon.of("documents.renew")).toEqual(Array(3).fill({ leaseIds: [replacement.leaseId] }));
      return;
    }
    const release = pauseReply("documents.release");
    const second = docs().closeSafely(key, "save", replacement, next === "handoff" ? async () => true : undefined);
    await vi.advanceTimersByTimeAsync(0);
    resume();
    await first;
    const locked = docs().closingDocs[replacement.id];
    if (next === "handoff") await vi.advanceTimersByTimeAsync(20_100);
    release();
    const closed = await second;
    expect(locked).toBe(true);
    expect(daemon.count("documents.renew")).toBe(0);
    expect(closed).toBe(true);
  },
);

import { expect, test, vi } from "vitest";
import { createEffectRunner } from "./effects";
import { journalWriter } from "./journalWriter";
import { keyId, memoryJournal, type OfflineJournal } from "./offlineJournal";
import { FakeDocumentsDaemon } from "./test-daemon";

const from = { root: "vault", path: "notes/a.md" };
const to = { root: "vault", path: "archive/a.md" };
const draft = { kind: "draft", seq: 1, baseRev: null, text: "offline" } as const;
const later = { ...draft, seq: 2, text: "later" };
const moving = (journal: OfflineJournal) => {
  const runner = createEffectRunner({
    journal,
    client: new FakeDocumentsDaemon(),
    windowId: "one",
    timers: { set: vi.fn(), clear: vi.fn() },
    dispatch: vi.fn(),
    acceptsOffline: () => true,
    applyText: vi.fn(),
  });
  const write = async (key: typeof from, text: string, seq = 1) => {
    runner.run("1", [{ type: "offlineJournal", key, text, seq, baseRev: null }]);
    await runner.settled();
  };
  return { runner, write };
};

test("a peer already moved the exact draft before this window received the rename", async () => {
  const journal = memoryJournal();
  const { runner, write } = moving(journal);
  await write(from, draft.text);
  await journal.move(() => to);
  await runner.moveOffline(from, to);
  await write(to, later.text, later.seq);
  expect(await journal.get(to)).toEqual(later);
  expect(await journal.get(from)).toBeUndefined();
});

test("failed persistence does not transfer the writer's permission", async () => {
  const journal = memoryJournal();
  const { runner, write } = moving(journal);
  await write(from, draft.text);
  const failed = vi.spyOn(journal, "move").mockImplementationOnce(async (rekey) => {
    rekey(from);
    throw new Error("aborted transaction");
  });
  await runner.moveOffline(from, to);
  failed.mockRestore();
  await journal.put(to, draft);
  await write(to, later.text, later.seq);
  expect(await journal.get(to)).toEqual(draft);
  await write(from, later.text, later.seq);
  expect(await journal.get(from)).toEqual(later);
});

test("a conflict leaves both drafts outside the moving document's new writes", async () => {
  const journal = memoryJournal();
  const { runner, write } = moving(journal);
  const other = { ...draft, text: "unrelated" };
  await write(from, draft.text);
  await journal.put(to, other);
  await runner.moveOffline(from, to);
  await write(to, later.text, later.seq);
  expect(await journal.get(from)).toEqual(draft);
  expect(await journal.get(to)).toEqual(other);
});

test("a pending save finishes before a rename, then new writes use only the new key", async () => {
  const journal = memoryJournal();
  const { runner, write } = moving(journal);
  let signal!: () => void;
  let resume!: () => void;
  const started = new Promise<void>((resolve) => {
    signal = resolve;
  });
  const release = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const save = journal.putIf.bind(journal);
  vi.spyOn(journal, "putIf").mockImplementationOnce(async (...args) => {
    signal();
    await release;
    return save(...args);
  });
  const oldWrite = write(from, draft.text);
  await started;
  const rename = runner.moveOffline(from, to);
  const newWrite = write(to, later.text, later.seq);
  resume();
  await Promise.all([oldWrite, rename, newWrite]);
  expect(await journal.get(from)).toBeUndefined();
  expect(await journal.get(to)).toEqual(later);
});

test("the writer never adopts a peer's replacement during a claim", async () => {
  const journal = memoryJournal();
  const writer = journalWriter(journal);
  await writer.put(from, draft, () => true);
  await journal.put(from, { ...draft, text: "replacement" });
  await writer.readClaim(from, () => false);
  expect(await writer.put(from, later, () => true)).toBe(false);
  expect(await journal.get(from)).toMatchObject({ text: "replacement" });
  expect((await journal.list()).map((row) => keyId(row.key))).toEqual([keyId(from)]);
});

test.each(["conflict", "missing source", "aborted"])(
  "an earlier claim at the destination grants no permission after a move (%s)",
  async (mode) => {
    const journal = memoryJournal();
    const writer = journalWriter(journal);
    const peer = { ...draft, text: "unrelated" };
    await journal.put(to, peer);
    await writer.readClaim(to, () => true);
    if (mode !== "missing source") await writer.put(from, draft, () => true);
    if (mode === "aborted") {
      vi.spyOn(journal, "move").mockRejectedValueOnce(new Error("aborted"));
      await expect(writer.move(from, to)).rejects.toThrow();
    } else await writer.move(from, to);
    await writer.readClaim(to, () => false);
    expect(await writer.put(to, later, () => true)).toBe(false);
    expect(await journal.get(to)).toEqual(peer);
    await writer.readClaim(to, () => true);
    expect(await writer.put(to, later, () => true)).toBe(true);
  },
);

test("a folder rename carries nested tombstones and replays only the named discard", async () => {
  const journal = memoryJournal();
  const { runner } = moving(journal);
  const nested = { ...from, path: "notes/inner/b.md" };
  const moved = { ...to, path: "archive/inner/b.md" };
  const other = { ...from, path: "notes-old/a.md" };
  const marker = { kind: "tombstone", dropUpto: 1, origin: "old", pendingOrigin: "next" } as const;
  await journal.put(from, marker);
  await journal.put(nested, { ...later, pendingDrop: marker });
  await journal.put(other, draft);
  await runner.moveOffline({ ...from, path: "notes" }, { ...to, path: "archive" });
  expect(await journal.get(from)).toBeUndefined();
  expect(await journal.get(nested)).toBeUndefined();
  expect(await journal.get(to)).toEqual(marker);
  expect(await journal.get(moved)).toEqual({ ...later, pendingDrop: marker });
  expect(await journal.get(other)).toEqual(draft);
  await runner.flushTombstones();
  expect(await journal.get(to)).toBeUndefined();
  expect(await journal.get(moved)).toEqual(later);
  expect(await journal.get(other)).toEqual(draft);
});

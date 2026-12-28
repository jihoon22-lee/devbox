import { expect, test } from "vitest";
import { keyId, memoryJournal, type OfflineEntry } from "./offlineJournal";

const from = { root: "vault", path: "notes/a.md" };
const to = { root: "vault", path: "moved/a.md" };
const draft = { kind: "draft", seq: 4, baseRev: null, text: "mine" } as const;
const marker = { kind: "tombstone", dropUpto: 3, origin: "first" } as const;

test.each([3, 4, 5])("a different destination draft (seq %i) is never ordered against the source", async (seq) => {
  const journal = memoryJournal();
  const peer = { ...draft, seq, text: "theirs" };
  await journal.put(from, draft);
  await journal.put(to, peer);
  await journal.move((key) => (keyId(key) === keyId(from) ? to : undefined));
  expect(await journal.get(from)).toEqual(draft);
  expect(await journal.get(to)).toEqual(peer);
});

test.each<OfflineEntry>([
  { ...draft, seq: 5, text: "newer" },
  { ...draft, text: "same number" },
  { ...draft, pendingDrop: marker },
  marker,
])("a replacement after enumeration stays at its original path (%j)", async (replacement) => {
  const journal = memoryJournal();
  await journal.put(from, draft);
  await journal.move(() => {
    void journal.put(from, replacement);
    return to;
  });
  expect(await journal.get(from)).toEqual(replacement);
  expect(await journal.get(to)).toBeUndefined();
});

test("a pending discard from another lease cannot be merged by sequence", async () => {
  const journal = memoryJournal();
  const peer = { ...draft, pendingDrop: { ...marker, origin: "second" } };
  await journal.put(from, { ...draft, pendingDrop: marker });
  await journal.put(to, peer);
  await journal.move(() => to);
  expect(await journal.get(from)).toEqual({ ...draft, pendingDrop: marker });
  expect(await journal.get(to)).toEqual(peer);
});

test("even byte-for-byte equal live entries can be two independent drafts", async () => {
  const journal = memoryJournal();
  await journal.put(from, draft);
  await journal.put(to, { ...draft });
  const result = await journal.move(() => to);
  expect(await journal.get(from)).toEqual(draft);
  expect(await journal.get(to)).toEqual(draft);
  expect(result).toEqual([{ key: from, entry: draft, to, status: "conflict" }]);
});

test("a replaced discard reports the actual recoverable source", async () => {
  const journal = memoryJournal();
  await journal.put(from, marker);
  const result = await journal.move(() => {
    void journal.put(from, draft);
    return to;
  });
  expect(result).toEqual([{ key: from, entry: draft, to, status: "conflict" }]);
  expect(await journal.get(from)).toEqual(draft);
  expect(await journal.get(to)).toBeUndefined();
});

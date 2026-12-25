import type { ChatTimeline, TimelineItem } from "../../../rpc/gen/rpc";
import { empty, type Timeline, trimmed, withChanges, withLive, withNewer, withOlder } from "./timeline";

const row = (position: number, over: Partial<TimelineItem> = {}): TimelineItem => ({
  position,
  atMs: position,
  turn: null,
  open: false,
  body: { kind: "answer", text: `r${position}`, questions: [] },
  part: 0,
  shown: null,
  ...over,
});
const page = (items: TimelineItem[], change = 1, more = false): ChatTimeline => ({ items, change, more });
const held = (positions: number[], more = false): Timeline => ({
  items: positions.map((p) => row(p)),
  change: 5,
  more,
  newer: false,
});
const positions = (timeline: Timeline) => timeline.items.map((item) => item.position);
const text = (item: TimelineItem) => (item.body.kind === "answer" ? item.body.text : "");

test("two overlapping pages leave one row each, in order", () => {
  const first = withOlder(empty, page([row(3), row(4), row(5)], 9, true));
  const both = withOlder(first, page([row(1), row(2), row(3), row(4)]));
  expect(positions(both)).toEqual([1, 2, 3, 4, 5]);
  expect(both.more).toBe(false);
  expect(both.items[2]).toBe(first.items[0]);
});

test("an older page does not take its change number, so an unread change is still asked for", () => {
  const now = { ...held([4, 5], true), change: 7 };
  const next = withOlder(now, page([row(2), row(3)], 9, true));
  expect(next.change).toBe(7);
  expect(next.more).toBe(true);
});

test("a row read again in the middle says nothing about older rows", () => {
  const now = held([3, 4, 5]);
  expect(withOlder(now, page([row(4, { open: true })], 9, true)).more).toBe(false);
});

test("changes add new rows, replace changed ones and keep the others as the same objects", () => {
  const now = held([1, 2, 3]);
  const next = withChanges(now, page([row(2, { part: 1 }), row(3), row(4)], 8));
  expect(positions(next)).toEqual([1, 2, 3, 4]);
  expect(next.change).toBe(8);
  expect(next.items[0]).toBe(now.items[0]);
  expect(next.items[2]).toBe(now.items[2]);
  expect(next.items[1]?.part).toBe(1);
});

test("with more rows in front, a change older than the first row is dropped", () => {
  const now = held([3, 4], true);
  const next = withChanges(now, page([row(1, { part: 2 }), row(5)], 8, true));
  expect(positions(next)).toEqual([3, 4, 5]);
  expect(next.more).toBe(true);
});

test("pieces 2, 3 and 4 on a row at part 3 add only 4", () => {
  const now: Timeline = { items: [row(1, { part: 3 }), row(2)], change: 1, more: false, newer: false };
  const { next, missed } = withLive(now, [
    { position: 1, part: 2, text: "b" },
    { position: 1, part: 3, text: "c" },
    { position: 1, part: 4, text: "d" },
  ]);
  expect(missed).toEqual([]);
  expect(next.items.map(text)).toEqual(["r1d", "r2"]);
  expect(next.items[0]?.part).toBe(4);
  expect(next.items[1]).toBe(now.items[1]);
});

test("a skipped piece marks the row as missed and leaves its text", () => {
  const now: Timeline = { items: [row(1, { part: 4 })], change: 1, more: false, newer: false };
  const { next, missed } = withLive(now, [
    { position: 1, part: 6, text: "f" },
    { position: 1, part: 7, text: "g" },
  ]);
  expect(missed).toEqual([1]);
  expect(next).toBe(now);
});

test("output takes pieces too; a row without text and a row not held are left alone", () => {
  const command = row(1, {
    body: { kind: "command", command: "ls", output: { text: "a", leftOut: 0 }, status: "running" },
  });
  const user = row(2, { body: { kind: "user", text: "hi" } });
  const now: Timeline = { items: [command, user], change: 1, more: false, newer: false };
  const { next, missed } = withLive(now, [
    { position: 1, part: 1, text: "b" },
    { position: 2, part: 3, text: "x" },
    { position: 9, part: 1, text: "y" },
  ]);
  expect(missed).toEqual([]);
  expect(next.items[0]?.body).toMatchObject({ output: { text: "ab", leftOut: 0 } });
  expect(next.items[1]).toBe(user);
});

test("trimming keeps the last rows and says there are more in front", () => {
  const now = held([1, 2, 3]);
  expect(trimmed(now, 3, "older")).toBe(now);
  const cut = trimmed(now, 2, "older");
  expect(positions(cut)).toEqual([2, 3]);
  expect(cut.more).toBe(true);
});

test("trimming from the newer side keeps the first rows and says there are more behind", () => {
  const cut = trimmed(held([1, 2, 3]), 2, "newer");
  expect(positions(cut)).toEqual([1, 2]);
  expect(cut).toMatchObject({ more: false, newer: true });
});

test("newer rows join behind, and say whether the end is reached", () => {
  const now = { ...held([3, 4], true), newer: true };
  const some = withNewer(now, [row(4, { part: 2 }), row(5)], false);
  expect(positions(some)).toEqual([3, 4, 5]);
  // A row that is held is left to the changes, and no number moves.
  expect(some.items[1]).toBe(now.items[1]);
  expect(some).toMatchObject({ change: 5, more: true, newer: true });
  expect(withNewer(some, [], true)).toMatchObject({ newer: false });
  expect(withNewer(some, [row(5)], false)).toBe(some);
});

test("with rows missing behind, a change after the last held row is dropped", () => {
  const now = { ...held([3, 4]), newer: true };
  const next = withChanges(now, page([row(4, { part: 1 }), row(5)], 8));
  expect(positions(next)).toEqual([3, 4]);
  expect(next).toMatchObject({ change: 8, newer: true });
  expect(next.items[1]?.part).toBe(1);
});

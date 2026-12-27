import type { ChatItemBody, ChatTimeline, LiveText, TimelineItem } from "../../../rpc/gen/rpc";
import { appendedRow, sameSeries } from "./resume";

/**
 * The rows held of one conversation, in position order and without a gap. `more`: there are older
 * rows. `newer`: there may be rows behind the last one that were not read.
 */
export interface Timeline {
  items: TimelineItem[];
  change: number;
  more: boolean;
  newer: boolean;
}
export const empty: Timeline = { items: [], change: 0, more: false, newer: false };

// Comparing a different part by serializing the whole answer twice can
// cost more than reading the suffix. An authoritative read can also
// replace the middle of a live row at the size limit.
const same = (a: TimelineItem, b: TimelineItem) =>
  a === b ||
  (a.part === b.part &&
    a.open === b.open &&
    a.turn === b.turn &&
    (a.continuation || b.continuation ? sameSeries(a, b) : JSON.stringify(a) === JSON.stringify(b)));

/** `next` in place of `held`, a row whose content did not change staying the same object. */
export function keeping(held: Timeline, next: Timeline): Timeline {
  const rows = new Map(held.items.map((item) => [item.position, item]));
  const items = next.items.map((item) => {
    const before = rows.get(item.position);
    return before && same(before, item) ? before : item;
  });
  return { ...next, items };
}

// The page's row wins, also with a lower `part`: a restarted daemon numbers the pieces again. A
// row that did not change stays the same object, so it is not drawn again.
function merged(held: TimelineItem[], page: TimelineItem[]): TimelineItem[] {
  const rows = new Map(held.map((item) => [item.position, item]));
  let changed = false;
  for (const item of page) {
    const before = rows.get(item.position);
    if (before && same(before, item)) continue;
    rows.set(item.position, item);
    changed = true;
  }
  return changed ? [...rows.values()].sort((a, b) => a.position - b.position) : held;
}

/** A page of older rows. Its `change` is not taken: rows changed since then were not read. */
export function withOlder(now: Timeline, page: ChatTimeline): Timeline {
  const items = merged(now.items, page.items);
  const first = now.items[0];
  // Only a page that reaches the front knows whether there is more in front of it.
  const front = !first || (page.items[0]?.position ?? 0) <= first.position;
  const more = front ? page.more : now.more;
  return items === now.items && more === now.more ? now : { ...now, items, more };
}

/**
 * Rows that join directly behind the last held one. `end`: the conversation's end is read. Their
 * `change` is not taken, and a row that is held is left to the changes.
 */
export function withNewer(now: Timeline, items: TimelineItem[], end: boolean): Timeline {
  const last = now.items.at(-1)?.position ?? 0;
  const behind = items.filter((item) => item.position > last);
  const newer = !end;
  if (!behind.length && newer === now.newer) return now;
  return { ...now, items: behind.length ? [...now.items, ...behind] : now.items, newer };
}

/** New and changed rows. `page.more` only asks to read on, so it is not kept here. */
export function withChanges(now: Timeline, page: ChatTimeline): Timeline {
  // With rows missing in front or behind, a change out there would leave a gap.
  const from = now.more ? (now.items[0]?.position ?? 0) : 0;
  const to = now.newer ? (now.items.at(-1)?.position ?? 0) : Number.POSITIVE_INFINITY;
  const items = merged(
    now.items,
    page.items.filter((item) => item.position >= from && item.position <= to),
  );
  return items === now.items && page.change === now.change ? now : { ...now, items, change: page.change };
}

// The kinds the daemon appends to (`ChatItemBody::append`). The daemon also bounds the text; its
// bounded body replaces this one when the text is saved.
function appended(body: ChatItemBody, text: string): ChatItemBody | undefined {
  switch (body.kind) {
    case "answer":
    case "thinking":
    case "plan":
      return { ...body, text: body.text + text };
    case "command":
    case "tool":
    case "preparation":
      return { ...body, output: { ...body.output, text: body.output.text + text } };
    default:
      return undefined;
  }
}

/** Joins pieces of text to their rows. `missed`: positions of rows with a piece missing. */
export function withLive(now: Timeline, live: LiveText[]): { next: Timeline; missed: number[] } {
  const places = new Map(now.items.map((item, index) => [item.position, index]));
  const missed = new Set<number>();
  let items = now.items;
  for (const piece of live) {
    const index = places.get(piece.position);
    const row = index === undefined ? undefined : items[index];
    if (index === undefined || !row) continue;
    // A replay or replacement can start at the old part number. An older
    // daemon sends neither field and keeps the original ordering rules.
    if (piece.continuation !== row.continuation) {
      if (row.open) missed.add(piece.position);
      continue;
    }
    if (piece.part <= row.part) continue;
    const body = appended(row.body, piece.text);
    if (!body) continue;
    if (piece.part > row.part + 1) {
      missed.add(piece.position);
      continue;
    }
    if (items === now.items) items = [...items];
    items[index] = appendedRow(row, { ...row, body, part: piece.part }, piece.text);
  }
  return { next: items === now.items ? now : { ...now, items }, missed: [...missed] };
}

/** At most `keep` rows: the others are let go on `side`. */
export function trimmed(now: Timeline, keep: number, side: "older" | "newer"): Timeline {
  if (now.items.length <= keep) return now;
  return side === "older"
    ? { ...now, items: now.items.slice(-keep), more: true }
    : { ...now, items: now.items.slice(0, keep), newer: true };
}

/** At most `keep` rows around `at`: the ones farthest from the reader go first. */
export function around(now: Timeline, at: number | "end", keep: number): Timeline {
  const { length } = now.items;
  if (length <= keep) return now;
  if (at === "end") return trimmed(now, keep, "older");
  const index = at - (now.items[0]?.position ?? 0);
  const from = Math.max(0, Math.min(index - Math.floor(keep / 2), length - keep));
  return trimmed(trimmed(now, length - from, "older"), keep, "newer");
}

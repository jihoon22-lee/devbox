import type { ChatItemBody, ChatTimeline, LiveText, TimelineItem } from "../../../rpc/gen/rpc";

/** The rows held of one conversation, in position order. `more`: there are older rows. */
export interface Timeline {
  items: TimelineItem[];
  change: number;
  more: boolean;
}
export const empty: Timeline = { items: [], change: 0, more: false };

// The page's row wins, also with a lower `part`: a restarted daemon numbers the pieces again. A
// row that did not change stays the same object, so it is not drawn again.
function merged(held: TimelineItem[], page: TimelineItem[]): TimelineItem[] {
  const rows = new Map(held.map((item) => [item.position, item]));
  let changed = false;
  for (const item of page) {
    const before = rows.get(item.position);
    if (before && JSON.stringify(before) === JSON.stringify(item)) continue;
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
  return items === now.items && more === now.more ? now : { items, change: now.change, more };
}

/** New and changed rows. `page.more` only asks to read on, so it is not kept here. */
export function withChanges(now: Timeline, page: ChatTimeline): Timeline {
  // With rows missing in front, a change before the first held row would leave a gap.
  const from = now.more ? (now.items[0]?.position ?? 0) : 0;
  const items = merged(
    now.items,
    page.items.filter((item) => item.position >= from),
  );
  return items === now.items && page.change === now.change ? now : { items, change: page.change, more: now.more };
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
    if (index === undefined || !row || piece.part <= row.part) continue;
    const body = appended(row.body, piece.text);
    if (!body) continue;
    if (piece.part > row.part + 1) {
      missed.add(piece.position);
      continue;
    }
    if (items === now.items) items = [...items];
    items[index] = { ...row, body, part: piece.part };
  }
  return { next: items === now.items ? now : { ...now, items }, missed: [...missed] };
}

/** The last `keep` rows. */
export function trimmed(now: Timeline, keep: number): Timeline {
  return now.items.length <= keep ? now : { items: now.items.slice(-keep), change: now.change, more: true };
}

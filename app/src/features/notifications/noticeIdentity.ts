import type { Notice } from "./store";

export type Occurrence = NonNullable<Notice["attention"]>;
export type ItemIdentity = Pick<Notice, "attention" | "atMs">;

export function compareOccurrence(a: Occurrence, b: Occurrence) {
  return a.seq !== undefined && b.seq !== undefined ? a.seq - b.seq : a.atMs - b.atMs;
}

export function sameItem(a: ItemIdentity, b: ItemIdentity) {
  return a.attention && b.attention
    ? compareOccurrence(a.attention, b.attention) === 0
    : !a.attention && !b.attention && a.atMs === b.atMs;
}

export function restoreNames(item: Notice, refresh: (item: Notice) => string): Notice {
  if (item.kind !== "agent" || !item.attention || item.namesRestored) return item;
  const body = refresh(item);
  return body === item.body ? item : { ...item, body, namesRestored: true };
}

// Reading and restoring names are independent edits. A fallback match between
// legacy and numbered receipts is too weak to copy a body across deliveries.
export function correctedBody(a: Notice, b: Notice) {
  if (
    a.namesRestored === b.namesRestored ||
    a.key !== b.key ||
    a.kind !== "agent" ||
    b.kind !== "agent" ||
    a.atMs !== b.atMs ||
    !a.attention ||
    !b.attention ||
    a.attention.atMs !== b.attention.atMs ||
    a.attention.seq !== b.attention.seq
  )
    return;
  return a.namesRestored ? a.body : b.body;
}

import { create } from "zustand";
import { type PersistStorage, persist } from "zustand/middleware";
import { wasDeleted } from "../agents/history/deleted";
import { runLink } from "../runs/search";
import { compareOccurrence, correctedBody, type ItemIdentity, restoreNames, sameItem } from "./noticeIdentity";

export interface NoticeTarget {
  to: "/agents" | "/terminal" | "/runs" | "/source" | "/notes" | "/tools" | "/settings";
  search?: Record<string, string>;
}
export interface Notice {
  key: string;
  id?: string;
  kind: "agent" | "run" | "error";
  title: string;
  body: string;
  namesRestored?: true;
  // Occurrence on the daemon. atMs remains local delivery time for click/read guards.
  attention?: { atMs: number; seq?: number };
  /** The place of the request it is about. Not in `attention`, which a read receipt replaces as a whole. */
  request?: number;
  atMs: number;
  read: boolean;
  target?: NoticeTarget;
}
// Only the occurrence ID goes into schedule history. The flag is not persisted.
export type NoticeInput = Omit<Notice, "atMs" | "read" | "namesRestored"> & { scheduleApproval?: boolean };
export const NOTICE_LIMIT = 100;
// Persist only occurrence IDs for unresolved schedules. At most 512 Ki code units
// before JSON encoding, independent of the display and recent receipt lists.
export const PENDING_SCHEDULE_LIMIT = 2048;
const paths = new Set(["/agents", "/terminal", "/runs", "/source", "/notes", "/tools", "/settings"]);
export function safeTarget(value: unknown): NoticeTarget | undefined {
  if (!value || typeof value !== "object") return;
  const { to, search } = value as Record<string, unknown>;
  if (typeof to !== "string" || !paths.has(to)) return;
  const cleaned: Record<string, string> = {};
  if (search && typeof search === "object" && !Array.isArray(search)) {
    const candidate = search as Record<string, unknown>;
    if (typeof candidate.id === "string" && candidate.id.trim()) cleaned.id = candidate.id;
    if (to === "/runs") Object.assign(cleaned, runLink(candidate));
    if (to === "/notes" && typeof candidate.rename === "string" && /^[0-9a-f]{1,64}$/.test(candidate.rename))
      cleaned.rename = candidate.rename;
    if (to === "/settings" && candidate.tab === "activity") cleaned.tab = "activity";
    if (to === "/agents" && (candidate.view === "list" || candidate.view === "grid")) cleaned.view = candidate.view;
  }
  return { to: to as NoticeTarget["to"], ...(Object.keys(cleaned).length ? { search: cleaned } : {}) };
}
const isPlace = (value: unknown) => Number.isSafeInteger(value) && (value as number) >= 0;
function occurrence(value: unknown): Notice["attention"] {
  if (!value || typeof value !== "object") return;
  const { atMs, seq } = value as Record<string, unknown>;
  if (typeof atMs !== "number" || !Number.isSafeInteger(atMs) || atMs < 0 || atMs > 8_640_000_000_000_000) return;
  return typeof seq === "number" && Number.isSafeInteger(seq) && seq >= 0 ? { atMs, seq } : { atMs };
}
function notices(value: unknown): Notice[] {
  if (!Array.isArray(value)) return [];
  const keys = new Set<string>();
  const items: Notice[] = [];
  for (const item of value) {
    if (
      !item ||
      typeof item !== "object" ||
      keys.has(item.key) ||
      typeof item.key !== "string" ||
      !item.key.trim() ||
      (item.kind === "agent" && wasDeleted(item.id ?? item.key.slice(6))) ||
      (item.kind !== "agent" && item.kind !== "run" && item.kind !== "error") ||
      typeof item.title !== "string" ||
      typeof item.body !== "string" ||
      typeof item.atMs !== "number" ||
      !Number.isFinite(item.atMs) ||
      item.atMs < 0 ||
      item.atMs > 8_640_000_000_000_000 ||
      typeof item.read !== "boolean"
    )
      continue;
    keys.add(item.key);
    const attention = item.kind === "agent" ? occurrence(item.attention) : undefined;
    items.push({
      key: item.key,
      kind: item.kind,
      title: item.title,
      body: item.body,
      atMs: item.atMs,
      attention,
      ...(attention && item.namesRestored === true ? { namesRestored: true as const } : {}),
      read: item.read,
      ...(typeof item.id === "string" ? { id: item.id } : {}),
      ...(isPlace(item.request) ? { request: item.request } : {}),
      target: safeTarget(item.target),
    });
    if (items.length === NOTICE_LIMIT) break;
  }
  return items;
}
const storageKey = "devbox.notifications";
type Receipt = { key: string; attention: NonNullable<Notice["attention"]> };
interface NoticeHistory {
  items: Notice[];
  receipts: Receipt[];
  scheduleReceipts: string[];
  pendingScheduleIds: string[];
  clearGeneration: number;
  unread: number;
}

interface ScheduleSnapshot {
  ids: string[];
  atStart: ReadonlySet<string>;
  seen?: ReadonlyMap<string, number>;
}

function sameIds(a: string[], b: string[]) {
  return a.length === b.length && a.every((id, i) => id === b[i]);
}

function scheduleIds(limit: number, ...groups: unknown[]) {
  const ids = new Set<string>();
  for (const group of groups) {
    if (!Array.isArray(group)) continue;
    for (const id of group) {
      if (typeof id === "string" && id.length <= 256 && id.trim() && !id.includes("\0")) ids.add(id);
      if (ids.size === limit) return [...ids];
    }
  }
  return [...ids];
}

// Other notice kinds can evict a read task before the daemon stops reporting it.
// Keep only the last task identities, never an extra copy of the notification text.
function history(
  items: Notice[],
  previous: unknown,
  scheduleReceipts: string[],
  pendingScheduleIds: string[],
  clearGeneration: number,
) {
  const receipts: Receipt[] = [];
  const keys = new Set<string>();
  for (const group of [items, Array.isArray(previous) ? previous : []]) {
    for (const item of group) {
      if (receipts.length === NOTICE_LIMIT) break;
      const key = item?.key;
      if (typeof key !== "string" || !key.startsWith("agent:") || key.length > 70 || keys.has(key)) continue;
      if (wasDeleted(key.slice(6))) continue;
      const attention = occurrence(item.attention);
      if (!attention) continue;
      receipts.push({ key, attention });
      keys.add(key);
    }
  }
  return { items, receipts, scheduleReceipts, pendingScheduleIds, clearGeneration, unread: unread(items) };
}

function readHistory(saved: unknown, legacyGeneration = 0) {
  const data = saved as Partial<NoticeHistory> | null;
  const items = notices(data?.items);
  // Older stores recorded only the displayed title to distinguish a trust skip from a failure.
  const approvals =
    data?.scheduleReceipts ??
    items.flatMap((item) =>
      item.kind === "run" && item.title === "예약 실행 승인 필요" && item.id && item.key === `run:${item.id}`
        ? [item.id]
        : [],
    );
  const recent = scheduleIds(NOTICE_LIMIT, approvals);
  const pending = scheduleIds(PENDING_SCHEDULE_LIMIT, data?.pendingScheduleIds ?? recent);
  const generation = data?.clearGeneration;
  return history(
    items,
    data?.receipts,
    recent,
    pending,
    typeof generation === "number" && Number.isSafeInteger(generation) && generation >= 0
      ? generation
      : legacyGeneration,
  );
}

// The baseline stays in this window. Never save a second copy of notice text.
function identities(history: Omit<NoticeHistory, "unread">) {
  return {
    generation: history.clearGeneration,
    pending: new Map(history.pendingScheduleIds.map((id) => [id, true])),
    recent: new Map(history.scheduleReceipts.map((id) => [id, true])),
    items: new Map(history.items.map(({ key, atMs, attention }) => [key, { atMs, attention }])),
    receipts: new Map(history.receipts.map(({ key, attention }) => [key, attention])),
  };
}
type Identities = ReturnType<typeof identities>;

function reconcile(saved: NoticeHistory, local: NoticeHistory, before?: Identities) {
  if (!before || saved.clearGeneration > local.clearGeneration) return saved;
  if (saved.clearGeneration < local.clearGeneration) return local;

  // An ID present before the write can be retired by either window. For
  // additions keep both windows' deliveries without restoring resolved ones.
  const localPending = new Set(local.pendingScheduleIds);
  const pending = scheduleIds(
    PENDING_SCHEDULE_LIMIT,
    saved.pendingScheduleIds.filter((id) => !before.pending.has(id) || localPending.has(id)),
    local.pendingScheduleIds.filter((id) => !before.pending.has(id)),
  );
  // Keep the saved order, promoting only deliveries made locally since the
  // failed write. Replacing an old Map value alone would leave it at the tail.
  const receipts = new Map(saved.receipts.map((receipt) => [receipt.key, receipt]));
  const unsaved: Receipt[] = [];
  for (const receipt of local.receipts) {
    const current = receipts.get(receipt.key);
    const order = current ? compareOccurrence(receipt.attention, current.attention) : 1;
    if (order < 0 || (order === 0 && receipt.attention.seq === undefined)) continue;
    const old = before.receipts.get(receipt.key);
    if (order > 0 && (!old || compareOccurrence(receipt.attention, old) > 0)) unsaved.push(receipt);
    receipts.set(receipt.key, receipt);
  }

  const shared = (item: Notice) => {
    const old = before.items.get(item.key);
    return !!old && sameItem(item, old);
  };
  const localItems = new Map(local.items.map((item) => [item.key, item]));
  const byKey = new Map<string, Notice>();
  const corrected = new Map<string, string>();
  for (const item of local.items) if (!shared(item)) byKey.set(item.key, item);
  for (const item of saved.items) {
    const current = localItems.get(item.key);
    if (!current && shared(item)) continue;
    if (current) {
      const body = correctedBody(item, current);
      if (body !== undefined) corrected.set(item.key, body);
      // Prefer daemon order when both occurrences carry it. A legacy item can
      // still be identified as the shared predecessor after a clock reversal.
      const order =
        item.attention && current.attention
          ? compareOccurrence(item.attention, current.attention)
          : Number(shared(current)) - Number(shared(item)) ||
            item.atMs - current.atMs ||
            (item.attention?.atMs ?? 0) - (current.attention?.atMs ?? 0);
      if (order < 0 || (order === 0 && !item.read)) {
        byKey.set(item.key, current);
        continue;
      }
    }
    byKey.set(item.key, item);
  }
  // Both lists are newest first even when the local clock moved backwards.
  // Compare clocks only between independent additions, never against a shared tail.
  // A competing repair can drop an entry that used to precede another
  // delivery. Discard obsolete entries before comparing the heads.
  const visible = (item: Notice) => {
    const chosen = byKey.get(item.key);
    return !!chosen && sameItem(item, chosen);
  };
  const left = local.items.filter(visible);
  const right = saved.items.filter(visible);
  const merged: Notice[] = [];
  let i = 0;
  let j = 0;
  while (i < left.length || j < right.length) {
    const a = left[i];
    const b = right[j];
    const takeLocal = !b || (a && !shared(a) && (shared(b) || a.atMs >= b.atMs));
    const key = (takeLocal ? a : b)!.key;
    // Advance both cursors on a shared entry even if only one window read it.
    if (a?.key === key) i++;
    if (b?.key === key) j++;
    const chosen = byKey.get(key);
    if (!chosen || (chosen !== a && chosen !== b)) continue;
    // Only now copy a corrected body. The cursor check needs the original object.
    const body = corrected.get(key);
    const next: Notice = body === undefined ? chosen : { ...chosen, body, namesRestored: true };
    // An evicted occurrence can still supersede a visible item in the other window.
    const latest = receipts.get(next.key)?.attention;
    if (!next.attention || !latest) merged.push(next);
    else if (compareOccurrence(next.attention, latest) >= 0) merged.push({ ...next, attention: latest });
  }
  return history(
    notices(merged),
    [...unsaved, ...receipts.values()],
    scheduleIds(
      NOTICE_LIMIT,
      local.scheduleReceipts.filter((id) => !before.recent.has(id)),
      saved.scheduleReceipts,
    ),
    pending,
    local.clearGeneration,
  );
}

// A getItem + setItem pair is not atomic across windows. Carry a bounded
// acknowledgement per writer in the same v0 record. An ordinary later write
// inherits our number. A racing write based on an older read does not.
const writer = Math.floor(Math.random() * Number.MAX_SAFE_INTEGER);
const WRITER_LIMIT = 16;

// Storage events can coalesce. Track the last change per identity to
// recover additions and retirements since an earlier write. One full list
// can replace another in a single mutation. No bodies or targets are retained.
function edits<T>(limit: number, same: (a: T, b: T) => boolean = Object.is) {
  const changes = new Map<string, { revision: number; old: T | undefined }>();
  return {
    record(before: Map<string, T>, after: Map<string, T>, revision: number) {
      for (const key of new Set([...before.keys(), ...after.keys()])) {
        const old = before.get(key);
        const next = after.get(key);
        if (old !== undefined && next !== undefined && same(old, next)) continue;
        changes.delete(key);
        changes.set(key, { revision, old });
        if (changes.size > 2 * limit) changes.delete(changes.keys().next().value!);
      }
    },
    undo(view: Map<string, T>, known: number) {
      for (const [key, { revision, old }] of changes) {
        if (revision <= known) continue;
        if (old === undefined) view.delete(key);
        else view.set(key, old);
      }
    },
  };
}

function changesSinceClear() {
  const items = edits<ItemIdentity>(NOTICE_LIMIT, sameItem);
  const receipts = edits<Receipt["attention"]>(NOTICE_LIMIT, (a, b) => compareOccurrence(a, b) === 0);
  const pending = edits<boolean>(PENDING_SCHEDULE_LIMIT);
  const recent = edits<boolean>(NOTICE_LIMIT);
  return {
    record(before: Identities, after: Identities, revision: number) {
      items.record(before.items, after.items, revision);
      receipts.record(before.receipts, after.receipts, revision);
      pending.record(before.pending, after.pending, revision);
      recent.record(before.recent, after.recent, revision);
    },
    baseline(view: Identities, known: number) {
      items.undo(view.items, known);
      receipts.undo(view.receipts, known);
      pending.undo(view.pending, known);
      recent.undo(view.recent, known);
      return view;
    },
  };
}

let changes = changesSinceClear();
let lastWrite = 0;
let beforeFailure: Identities | undefined;
let observed: Identities | undefined;
let writers = new Map<number, number>();
let repair = false;
let repairing = false;
let readable = true;

function readWriters(saved: unknown) {
  const values = (saved as { writers?: unknown } | null)?.writers;
  const out = new Map<number, number>();
  if (Array.isArray(values)) {
    for (const entry of values.slice(0, WRITER_LIMIT)) {
      if (!Array.isArray(entry)) continue;
      const [id, n] = entry;
      if (Number.isSafeInteger(id) && id >= 0 && Number.isSafeInteger(n) && n > 0 && n < Number.MAX_SAFE_INTEGER)
        out.set(id, n);
    }
  }
  return out;
}

function synchronize(raw: unknown, local: NoticeHistory) {
  const saved = readHistory(raw, local.clearGeneration);
  writers = readWriters(raw);
  readable = true;
  const known = writers.get(writer) ?? 0;
  // Don't resurrect data after clear, a legacy replacement or displacement
  // by a full set of other, more recent writers.
  const displaced = !known && writers.size === WRITER_LIMIT && lastWrite <= Math.min(...writers.values());
  if (lastWrite && (!writers.size || saved.clearGeneration > local.clearGeneration || displaced)) {
    lastWrite = 0;
    changes = changesSinceClear();
  }
  const rows = (raw as NoticeHistory | null)?.items;
  repair =
    known < lastWrite ||
    (Array.isArray(rows) &&
      rows.some((item) => item?.kind === "agent" && wasDeleted(item.id ?? String(item.key).slice(6))));
  const before = repair ? changes.baseline(beforeFailure ?? identities(local), known) : beforeFailure;
  const result = reconcile(saved, local, before);
  observed = identities(saved);
  if (beforeFailure) beforeFailure = observed;
  return result === saved ? saved : readHistory(result);
}

function latest(fallback: NoticeHistory) {
  try {
    const raw = localStorage.getItem(storageKey);
    return synchronize(raw === null ? null : JSON.parse(raw)?.state, fallback);
  } catch {
    // Never replace an unreadable record with the last state of this window.
    observed = beforeFailure ?? identities(fallback);
    readable = false;
    return readHistory(fallback);
  }
}

const storage: PersistStorage<Omit<NoticeHistory, "unread">> = {
  getItem(name) {
    // A denied read must fail hydration, not look like an explicit clear.
    const raw = localStorage.getItem(name);
    return raw === null ? null : JSON.parse(raw);
  },
  setItem(name, { state, version }) {
    const before = observed ?? identities(readHistory(null, state.clearGeneration));
    const highest = Math.max(lastWrite, ...writers.values());
    // Repairs acknowledge the missing mutation without creating a new one.
    const number = repairing ? lastWrite : highest + 1;
    const next = new Map(state.clearGeneration > before.generation ? [] : writers);
    next.set(writer, number);
    const stamps = [...next].sort((a, b) => b[1] - a[1]).slice(0, WRITER_LIMIT);
    if (readable) {
      try {
        localStorage.setItem(name, JSON.stringify({ state: { ...state, writers: stamps }, version }));
        if (!repairing) {
          if (state.clearGeneration > before.generation) changes = changesSinceClear();
          else if (observed) changes.record(before, identities(state), number);
          lastWrite = number;
        }
        observed = undefined;
        writers = new Map(stamps);
        beforeFailure = undefined;
        repair = false;
        return;
      } catch {
        // Retry from memory on the next mutation.
      }
    }
    beforeFailure = before;
  },
  removeItem(name) {
    try {
      localStorage.removeItem(name);
    } catch {
      /* Optional persistence. */
    }
  },
};

const unread = (items: Notice[]) => items.filter((item) => !item.read).length;
function prepend(previous: NoticeHistory, newestFirst: NoticeInput[], pending?: string[]) {
  const atMs = Date.now();
  const items = notices([...newestFirst.map((notice) => ({ ...notice, atMs, read: false })), ...previous.items]);
  const approvals = newestFirst.flatMap((item) => (item.kind === "run" && item.scheduleApproval ? [item.id] : []));
  // Live delivery can precede the first snapshot. Preserve confirmed pending IDs
  // first, even if the next live event overflows the separate recent history.
  return history(
    items,
    previous.receipts,
    scheduleIds(NOTICE_LIMIT, approvals, previous.scheduleReceipts),
    pending ??
      (approvals.length
        ? scheduleIds(PENDING_SCHEDULE_LIMIT, previous.pendingScheduleIds, approvals)
        : previous.pendingScheduleIds),
    previous.clearGeneration,
  );
}
interface Store extends NoticeHistory {
  idleSnoozeUntilMs: number;
  push: (notice: NoticeInput) => void;
  pushBatch: (newestFirst: NoticeInput[], refreshBody?: (item: Notice) => string) => void;
  pushOnce: (notice: NoticeInput) => boolean;
  pushOnceBatch: <T extends NoticeInput>(newestFirst: T[], snapshot?: ScheduleSnapshot) => T[];
  markRead: (key: string) => void;
  markReadIfUnchanged: (key: string, beforeOrAtMs: number) => void;
  markAllRead: () => void;
  clear: () => void;
  snoozeIdle: (durationMs: number) => void;
  clearIdleSnooze: () => void;
}
export const useNotifications = create<Store>()(
  persist(
    (set, get) => ({
      ...readHistory(null),
      idleSnoozeUntilMs: 0,
      push: (notice) => get().pushBatch([notice]),
      pushBatch: (newestFirst, refreshBody) => {
        if (!newestFirst.length && !refreshBody) return;
        const previous = latest(get());
        if (refreshBody) previous.items = previous.items.map((item) => restoreNames(item, refreshBody));
        set(newestFirst.length ? prepend(previous, newestFirst) : previous);
      },
      pushOnce: (notice) => get().pushOnceBatch([notice]).length > 0,
      pushOnceBatch: (newestFirst, snapshot) => {
        if (!newestFirst.length && !snapshot) return [];
        // Check the whole snapshot against the same persisted list before evicting its tail.
        const previous = latest(get());
        const keys = new Set(previous.items.map((item) => item.key));
        for (const id of previous.scheduleReceipts) keys.add(`run:${id}`);
        for (const id of previous.pendingScheduleIds) keys.add(`run:${id}`);
        const fresh = newestFirst.filter(({ key }) => {
          if (keys.has(key)) return false;
          keys.add(key);
          return true;
        });
        // A complete, current response retires missing IDs. Keep deliveries
        // made while it was in flight, including ones written by another window.
        // A temporarily missing ID can be known only to this session. Only an
        // explicit clear since its first delivery prevents restoring it.
        const active =
          snapshot &&
          scheduleIds(
            PENDING_SCHEDULE_LIMIT + NOTICE_LIMIT,
            snapshot.ids.filter(
              (id) => keys.has(`run:${id}`) || snapshot.seen?.get(`run:${id}`) === previous.clearGeneration,
            ),
            previous.pendingScheduleIds.filter((id) => !snapshot.atStart.has(id)),
          );
        const pending = active?.slice(0, PENDING_SCHEDULE_LIMIT);
        const next = fresh.length ? prepend(previous, fresh, pending) : { ...previous };
        if (pending) next.pendingScheduleIds = pending;
        // At capacity avoid filling both lists with the same IDs. Protect the
        // overflow in the existing recent ring without increasing either bound.
        if (active && active.length > PENDING_SCHEDULE_LIMIT)
          next.scheduleReceipts = scheduleIds(
            NOTICE_LIMIT,
            active.slice(PENDING_SCHEDULE_LIMIT),
            next.scheduleReceipts,
          );
        if (
          fresh.length ||
          beforeFailure ||
          repair ||
          !sameIds(next.pendingScheduleIds, previous.pendingScheduleIds) ||
          !sameIds(next.scheduleReceipts, previous.scheduleReceipts)
        )
          set(next);
        return fresh;
      },
      markRead: (key) => get().markReadIfUnchanged(key, Number.POSITIVE_INFINITY),
      markReadIfUnchanged: (key, beforeOrAtMs) => {
        const previous = latest(get());
        const items = previous.items.map((item) =>
          item.key === key && item.atMs <= beforeOrAtMs ? { ...item, read: true } : item,
        );
        set({ ...previous, items, unread: unread(items) });
      },
      markAllRead: () => {
        const previous = latest(get());
        const items = previous.items.map((item) => ({ ...item, read: true }));
        set({ ...previous, items, unread: 0 });
      },
      clear: () => set(readHistory(null, latest(get()).clearGeneration + 1)),
      snoozeIdle: (durationMs) => set({ ...latest(get()), idleSnoozeUntilMs: Date.now() + Math.max(0, durationMs) }),
      clearIdleSnooze: () => set({ ...latest(get()), idleSnoozeUntilMs: 0 }),
    }),
    {
      name: storageKey,
      storage,
      partialize: ({ items, receipts, scheduleReceipts, pendingScheduleIds, clearGeneration }) => ({
        items,
        receipts,
        scheduleReceipts,
        pendingScheduleIds,
        clearGeneration,
      }),
      merge: (saved, current) => ({ ...current, ...synchronize(saved, current) }),
    },
  ),
);

export function noticeTasks() {
  const local = useNotifications.getState();
  return [local, latest(local)].flatMap(({ items, receipts }) => [
    ...items.flatMap((item) => (item.kind === "agent" ? [item.id ?? item.key.slice(6)] : [])),
    ...receipts.map((item) => item.key.slice(6)),
  ]);
}

export const forgetNotices = () => useNotifications.setState(latest(useNotifications.getState()));

// A popout may retain errors too. Read the latest persisted list before mutations,
// then refresh other windows on storage events so they do not overwrite stale history.
window.addEventListener("storage", (event) => {
  if (event.key !== storageKey && event.key !== null) return;
  try {
    if (event.storageArea && event.storageArea !== localStorage) return;
  } catch {
    return;
  }
  repair = false;
  void useNotifications.persist.rehydrate();
  if (!repair || beforeFailure) return;
  // Recheck the live value, never write the payload of a delayed storage event.
  const next = latest(useNotifications.getState());
  if (!repair || !readable) return;
  repairing = true;
  try {
    useNotifications.setState(next);
  } finally {
    repairing = false;
  }
});

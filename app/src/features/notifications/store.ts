import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";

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
  // Occurrence on the daemon. atMs remains local delivery time for click/read guards.
  attention?: { atMs: number; seq?: number };
  atMs: number;
  read: boolean;
  target?: NoticeTarget;
}
// Only the occurrence ID goes into schedule history. The flag is not persisted.
export type NoticeInput = Omit<Notice, "atMs" | "read"> & { scheduleApproval?: boolean };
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
    if (to === "/runs") {
      for (const key of ["projectId", "runId", "task"])
        if (typeof candidate[key] === "string" && candidate[key].trim()) cleaned[key] = candidate[key];
    }
    if (to === "/notes" && typeof candidate.rename === "string" && /^[0-9a-f]{1,64}$/.test(candidate.rename))
      cleaned.rename = candidate.rename;
    if (to === "/settings" && candidate.tab === "activity") cleaned.tab = "activity";
    if (to === "/agents" && (candidate.view === "list" || candidate.view === "grid")) cleaned.view = candidate.view;
  }
  return { to: to as NoticeTarget["to"], ...(Object.keys(cleaned).length ? { search: cleaned } : {}) };
}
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
    items.push({
      key: item.key,
      kind: item.kind,
      title: item.title,
      body: item.body,
      atMs: item.atMs,
      attention: item.kind === "agent" ? occurrence(item.attention) : undefined,
      read: item.read,
      ...(typeof item.id === "string" ? { id: item.id } : {}),
      target: safeTarget(item.target),
    });
    if (items.length === NOTICE_LIMIT) break;
  }
  return items;
}
const storageKey = "devbox.notifications";
// Keep only the shared identities, without message contents, while retrying.
// This distinguishes new local deliveries from entries evicted in another window.
function failureBase(history: NoticeHistory) {
  return {
    pending: new Set(history.pendingScheduleIds),
    items: new Map(history.items.map(({ key, atMs, attention }) => [key, { atMs, attention }])),
    receipts: new Map(history.receipts.map(({ key, attention }) => [key, attention])),
  };
}
let beforeFailure: ReturnType<typeof failureBase> | undefined;
const storage = createJSONStorage(() => ({
  // Zustand treats a failed read as failed hydration. Returning null instead
  // would make a temporary denial indistinguishable from an explicit clear.
  getItem: (name: string) => localStorage.getItem(name),
  setItem: (name: string, value: string) => {
    try {
      localStorage.setItem(name, value);
      beforeFailure = undefined;
    } catch {
      const before = readStorage();
      if (before) beforeFailure = failureBase(before);
      else beforeFailure ??= failureBase(readHistory(null));
    }
  },
  removeItem: (name: string) => {
    try {
      localStorage.removeItem(name);
    } catch {
      /* Optional persistence. */
    }
  },
}));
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

function readStorage(legacyGeneration = 0) {
  try {
    const raw = localStorage.getItem(storageKey);
    if (raw === null) return;
    const saved: unknown = JSON.parse(raw);
    return readHistory((saved as { state?: unknown } | null)?.state, legacyGeneration);
  } catch {
    return;
  }
}

function compareOccurrence(a: Receipt["attention"], b: Receipt["attention"]) {
  return a.seq !== undefined && b.seq !== undefined ? a.seq - b.seq : a.atMs - b.atMs;
}

function reconcile(saved: NoticeHistory, local: NoticeHistory) {
  const before = beforeFailure;
  if (!before || saved.clearGeneration > local.clearGeneration) return saved;
  if (saved.clearGeneration < local.clearGeneration) return local;

  // An ID present before the failure can be retired by either window. For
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
    if (!old) return false;
    if (item.attention && old.attention) return compareOccurrence(item.attention, old.attention) === 0;
    return !item.attention && !old.attention && item.atMs === old.atMs;
  };
  const localItems = new Map(local.items.map((item) => [item.key, item]));
  const byKey = new Map<string, Notice>();
  for (const item of local.items) if (!shared(item)) byKey.set(item.key, item);
  for (const item of saved.items) {
    const current = localItems.get(item.key);
    if (!current && shared(item)) continue;
    if (current) {
      // Delivery clocks can go backwards. Carry a read only across the same occurrence.
      const order =
        item.attention && current.attention
          ? compareOccurrence(item.attention, current.attention)
          : item.atMs - current.atMs || (item.attention?.atMs ?? 0) - (current.attention?.atMs ?? 0);
      if (order < 0 || (order === 0 && !item.read)) {
        byKey.set(item.key, current);
        continue;
      }
    }
    byKey.set(item.key, item);
  }
  // An evicted occurrence can still supersede a visible item in the other window.
  const items = notices(
    [...byKey.values()]
      .sort((a, b) => b.atMs - a.atMs)
      .flatMap((item) => {
        const latest = receipts.get(item.key)?.attention;
        if (!item.attention || !latest) return [item];
        return compareOccurrence(item.attention, latest) < 0 ? [] : [{ ...item, attention: latest }];
      }),
  );
  return history(
    items,
    [...unsaved, ...receipts.values()],
    scheduleIds(NOTICE_LIMIT, local.scheduleReceipts, saved.scheduleReceipts),
    pending,
    local.clearGeneration,
  );
}

function latest(fallback: NoticeHistory) {
  const saved = readStorage(fallback.clearGeneration);
  return saved ? reconcile(saved, fallback) : fallback;
}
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
  pushBatch: (newestFirst: NoticeInput[]) => void;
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
      pushBatch: (newestFirst) => {
        if (newestFirst.length) set(prepend(latest(get()), newestFirst));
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
      merge: (saved, current) => {
        const stored = readHistory(saved, current.clearGeneration);
        const history = reconcile(stored, current);
        if (beforeFailure) beforeFailure = failureBase(stored);
        return { ...current, ...history };
      },
    },
  ),
);

// A popout may retain errors too. Read the latest persisted list before mutations,
// then refresh other windows on storage events so they do not overwrite stale history.
window.addEventListener("storage", (event) => {
  if (event.key !== storageKey && event.key !== null) return;
  if (event.storageArea && event.storageArea !== localStorage) return;
  // Rehydrate without writing the value back over newer work in another window.
  void useNotifications.persist.rehydrate();
});

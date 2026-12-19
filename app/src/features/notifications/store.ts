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
let unsaved = false;
const storage = createJSONStorage(() => ({
  getItem: (name: string) => {
    try {
      return localStorage.getItem(name);
    } catch {
      return null;
    }
  },
  setItem: (name: string, value: string) => {
    try {
      localStorage.setItem(name, value);
      unsaved = false;
    } catch {
      unsaved = true; /* A readable old value must not overwrite newer memory. */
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
}

function scheduleIds(...groups: unknown[]) {
  const ids = new Set<string>();
  for (const group of groups) {
    if (!Array.isArray(group)) continue;
    for (const id of group) {
      if (typeof id === "string" && id.length <= 256 && id.trim() && !id.includes("\0")) ids.add(id);
      if (ids.size === NOTICE_LIMIT) return [...ids];
    }
  }
  return [...ids];
}

// Other notice kinds can evict a read task before the daemon stops reporting it.
// Keep only the last task identities, never an extra copy of the notification text.
function history(items: Notice[], previous: unknown, scheduleReceipts: string[]) {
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
  return { items, receipts, scheduleReceipts, unread: unread(items) };
}

function readHistory(saved: unknown) {
  const data = saved as { items?: unknown; receipts?: unknown; scheduleReceipts?: unknown } | null;
  const items = notices(data?.items);
  // Older stores recorded only the displayed title to distinguish a trust skip from a failure.
  const approvals =
    data?.scheduleReceipts ??
    items.flatMap((item) =>
      item.kind === "run" && item.title === "예약 실행 승인 필요" && item.id && item.key === `run:${item.id}`
        ? [item.id]
        : [],
    );
  return history(items, data?.receipts, scheduleIds(approvals));
}

function latest(fallback: NoticeHistory) {
  if (unsaved) return fallback;
  try {
    const raw = localStorage.getItem(storageKey);
    if (raw === null) return fallback;
    const saved: unknown = JSON.parse(raw);
    return readHistory((saved as { state?: unknown } | null)?.state);
  } catch {
    return fallback;
  }
}
const unread = (items: Notice[]) => items.filter((item) => !item.read).length;
function prepend(previous: NoticeHistory, newestFirst: NoticeInput[]) {
  const atMs = Date.now();
  const items = notices([...newestFirst.map((notice) => ({ ...notice, atMs, read: false })), ...previous.items]);
  const approvals = newestFirst.flatMap((item) => (item.kind === "run" && item.scheduleApproval ? [item.id] : []));
  return history(items, previous.receipts, scheduleIds(approvals, previous.scheduleReceipts));
}
interface Store extends NoticeHistory {
  unread: number;
  idleSnoozeUntilMs: number;
  push: (notice: NoticeInput) => void;
  pushBatch: (newestFirst: NoticeInput[]) => void;
  pushOnce: (notice: NoticeInput) => boolean;
  pushOnceBatch: <T extends NoticeInput>(newestFirst: T[]) => T[];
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
      items: [],
      receipts: [],
      scheduleReceipts: [],
      unread: 0,
      idleSnoozeUntilMs: 0,
      push: (notice) => get().pushBatch([notice]),
      pushBatch: (newestFirst) => {
        if (newestFirst.length) set(prepend(latest(get()), newestFirst));
      },
      pushOnce: (notice) => get().pushOnceBatch([notice]).length > 0,
      pushOnceBatch: (newestFirst) => {
        if (!newestFirst.length) return [];
        // Check the whole snapshot against the same persisted list before evicting its tail.
        const previous = latest(get());
        const keys = new Set(previous.items.map((item) => item.key));
        for (const id of previous.scheduleReceipts) keys.add(`run:${id}`);
        const fresh = newestFirst.filter(({ key }) => {
          if (keys.has(key)) return false;
          keys.add(key);
          return true;
        });
        if (fresh.length) set(prepend(previous, fresh));
        return fresh;
      },
      markRead: (key) => get().markReadIfUnchanged(key, Number.POSITIVE_INFINITY),
      markReadIfUnchanged: (key, beforeOrAtMs) => {
        const previous = latest(get());
        const items = previous.items.map((item) =>
          item.key === key && item.atMs <= beforeOrAtMs ? { ...item, read: true } : item,
        );
        set({ items, receipts: previous.receipts, scheduleReceipts: previous.scheduleReceipts, unread: unread(items) });
      },
      markAllRead: () => {
        const previous = latest(get());
        const items = previous.items.map((item) => ({ ...item, read: true }));
        set({ items, receipts: previous.receipts, scheduleReceipts: previous.scheduleReceipts, unread: 0 });
      },
      clear: () => set({ items: [], receipts: [], scheduleReceipts: [], unread: 0 }),
      snoozeIdle: (durationMs) => set({ idleSnoozeUntilMs: Date.now() + Math.max(0, durationMs) }),
      clearIdleSnooze: () => set({ idleSnoozeUntilMs: 0 }),
    }),
    {
      name: storageKey,
      storage,
      partialize: ({ items, receipts, scheduleReceipts }) => ({ items, receipts, scheduleReceipts }),
      merge: (saved, current) => ({ ...current, ...readHistory(saved) }),
    },
  ),
);

// A popout may retain errors too. Read the latest persisted list before mutations,
// then refresh other windows on storage events so they do not overwrite stale history.
window.addEventListener("storage", (event) => {
  if (unsaved || (event.key !== storageKey && event.key !== null)) return;
  if (event.storageArea && event.storageArea !== localStorage) return;
  const current = useNotifications.getState();
  const { items, receipts, scheduleReceipts } = latest({ items: [], receipts: [], scheduleReceipts: [] });
  if (
    JSON.stringify(items) !== JSON.stringify(current.items) ||
    JSON.stringify(receipts) !== JSON.stringify(current.receipts) ||
    JSON.stringify(scheduleReceipts) !== JSON.stringify(current.scheduleReceipts)
  )
    useNotifications.setState({ items, receipts, scheduleReceipts, unread: unread(items) });
});

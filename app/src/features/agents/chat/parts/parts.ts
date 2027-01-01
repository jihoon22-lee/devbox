// The images and the quotes beside each draft. Every window shares the storage, so each change starts from what is
// stored now and leaves the other tasks as they are. The bytes of an image are never in here.
import { create } from "zustand";
import type { ChatImage, ContextSource } from "../../../../rpc/gen/rpc";
import { validSource } from "../../context/model";
import { draftSaved, writing, writingNow } from "../../detail/writing";
import { markDeleted, wasDeleted } from "../../history/deleted";
import type { Quote, QuoteSource } from "../../quotes/quote";
import type { SentParts } from "../submitAttempts";

export interface DraftParts {
  images: ChatImage[];
  /** What some window began to upload and did not end. */
  pending: { id: string; name: string }[];
  quotes: Quote[];
}
type Parts = Record<string, DraftParts>;

const KEY = "devbox.agentParts";
const NONE: DraftParts = { images: [], pending: [], quotes: [] };
/** The version on which this window's pending changes were made. */
const unsaved = new Map<string, { base: DraftParts; asked?: DraftParts }>();

export { wasDeleted };

export function sameChildAnswer(a: Quote, b: Quote) {
  return (
    a.source.kind === "child" && b.source.kind === "child" && a.source.number === b.source.number && a.text === b.text
  );
}

function recovered(shared: DraftParts, base: DraftParts, held = NONE, conflict?: () => void): DraftParts {
  function merge<T extends { id: string }>(current: T[], before: T[], local: T[]) {
    const prior = new Map(before.map((item) => [item.id, item]));
    const mine = new Map(local.map((item) => [item.id, item]));
    const merged = new Map(current.map((item) => [item.id, item]));
    for (const [id, old] of prior) {
      const next = mine.get(id);
      const saved = merged.get(id);
      const original = JSON.stringify(old);
      if (original === JSON.stringify(next)) continue;
      if (original !== JSON.stringify(saved) && JSON.stringify(next) !== JSON.stringify(saved)) conflict?.();
      if (next) merged.set(id, next);
      else merged.delete(id);
    }
    for (const item of local) if (!prior.has(item.id) && !merged.has(item.id)) merged.set(item.id, item);
    return [...merged.values()];
  }
  return {
    images: merge(shared.images, base.images, held.images),
    pending: merge(shared.pending, base.pending, held.pending),
    // A different window can have saved the same child result under a different quote ID.
    quotes: merge(shared.quotes, base.quotes, held.quotes).filter(
      (q, i, all) => !all.some((earlier, j) => j < i && sameChildAnswer(earlier, q)),
    ),
  };
}

type Shape = Record<string, unknown>;
const isShape = (value: unknown): value is Shape => !!value && typeof value === "object" && !Array.isArray(value);
const texts = (value: Shape, ...keys: string[]) => keys.every((key) => typeof value[key] === "string");
const numbers = (value: Shape, ...keys: string[]) => keys.every((key) => typeof value[key] === "number");
/** The keys of `keys` that are there. */
const given = (value: Shape, ...keys: string[]) => keys.filter((key) => value[key] !== undefined);

const isImage = (value: unknown): value is ChatImage =>
  isShape(value) && texts(value, "id", "name", "mime") && numbers(value, "size");
const isPending = (value: unknown): value is DraftParts["pending"][number] =>
  isShape(value) && texts(value, "id", "name");
function isSource(value: unknown): value is QuoteSource {
  if (!isShape(value)) return false;
  switch (value.kind) {
    case "file":
      return (
        texts(value, "path", ...given(value, "task", "view")) &&
        numbers(value, ...given(value, "from"), ...given(value, "to"))
      );
    case "diff":
      return (
        texts(value, "path", ...given(value, "task", "view", "prefix")) &&
        (typeof value.task === "string" || typeof value.view === "string") &&
        numbers(value, "from", "to") &&
        (value.side === "old" || value.side === "new")
      );
    case "turn":
      return (
        texts(value, "path", "turn", "task") &&
        numbers(value, ...given(value, "from", "to")) &&
        [undefined, "old", "new"].includes(value.side as string | undefined)
      );
    case "note":
      return texts(value, "root", "path") && numbers(value, "from", "to", ...given(value, "startColumn", "endColumn"));
    case "child":
      return texts(value, "title") && numbers(value, "number");
    case "terminal":
    case "reference":
    case "log":
      return texts(value, "title");
    default:
      return false;
  }
}
const isQuote = (value: unknown): value is Quote =>
  isShape(value) &&
  texts(value, "id", "text", "note", ...given(value, "hash", "edit")) &&
  numbers(value, "masked", "atMs") &&
  [undefined, "changed", "gone", "unknown"].includes(value.changed as Quote["changed"]) &&
  isSource(value.source) &&
  (value.source.kind === "reference"
    ? isShape(value.reference) &&
      !Object.hasOwn(value.reference, "excerpt") &&
      validSource({ ...value.reference, excerpt: value.text } as ContextSource) &&
      (value.reference.masked ?? 0) === value.masked
    : value.reference === undefined);

const listOf = <T>(value: unknown, is: (each: unknown) => each is T): T[] =>
  Array.isArray(value) ? value.filter(is) : [];
const isEmpty = ({ images, pending, quotes }: DraftParts) => !images.length && !pending.length && !quotes.length;
const same = (a = NONE, b = NONE) => JSON.stringify(a) === JSON.stringify(b);

/** `undefined`: nothing that can be read. */
function parsed(raw: string | null): Parts | undefined {
  try {
    const all: unknown = JSON.parse(raw ?? "null");
    if (!isShape(all)) return undefined;
    const parts: Parts = {};
    for (const [task, value] of Object.entries(all)) {
      if (!isShape(value)) continue;
      const own = {
        images: listOf(value.images, isImage),
        pending: listOf(value.pending, isPending),
        quotes: listOf(value.quotes, isQuote),
      };
      if (!isEmpty(own)) parts[task] = own;
    }
    return parts;
  } catch {
    return undefined;
  }
}
function stored(): Parts | undefined {
  try {
    return parsed(localStorage.getItem(KEY)) ?? {};
  } catch {
    return undefined;
  }
}
/** Whether the storage took them. */
function store(parts: Parts): boolean {
  try {
    localStorage.setItem(KEY, JSON.stringify(parts));
    return true;
  } catch {
    return false;
  }
}
function withOwn(parts: Parts, task: string, own: DraftParts): Parts {
  const { [task]: _, ...others } = parts;
  return isEmpty(own) ? others : { ...others, [task]: own };
}
const without = (parts: Parts, tasks: ReadonlySet<string>): Parts =>
  Object.fromEntries(Object.entries(parts).filter(([task]) => !tasks.has(task)));

function withoutSent({ images, pending, quotes }: DraftParts, gone: SentParts) {
  return {
    images: images.filter(({ id }) => !gone.images.includes(id)),
    pending,
    quotes: quotes.filter(({ id, edit }) => !gone.quotes.includes(id) || (gone.edits && gone.edits[id] !== edit)),
  };
}

type QuoteChange = { quote: Quote; note?: string };

/** Storage may have advanced since the row was rendered. Stage each edit or
 * removal on the displayed quote, retaining the base through further input. */
function stageQuote(task: string, mine: DraftParts, { quote, note }: QuoteChange): DraftParts {
  const index = mine.quotes.findIndex((q) => q.id === quote.id);
  const at = index < 0 ? mine.quotes.length : index;
  const quotes = mine.quotes.slice();
  if (!unsaved.has(task)) {
    quotes[at] = quote;
    unsaved.set(task, { base: { ...mine, quotes: quotes.slice() } });
  }
  if (note === undefined) quotes.splice(at, 1);
  else quotes[at] = { ...quote, note, edit: crypto.randomUUID() };
  return { ...mine, quotes };
}

/** Show the saved comments that the pending choice can replace, including removals. */
export function disputedQuotes(task: string) {
  const local = unsaved.get(task);
  const saved = local?.asked;
  if (!local || !saved) return [];
  return local.base.quotes.flatMap((quote, index) => {
    const mine = partsOf(task).quotes.find((q) => q.id === quote.id);
    const other = saved.quotes.find((q) => q.id === quote.id);
    if (JSON.stringify(mine) === JSON.stringify(quote) || JSON.stringify(mine) === JSON.stringify(other)) return [];
    return [{ quote, at: index + 1, removed: !mine, other }];
  });
}

export const useParts = create<{
  parts: Parts;
  conflicts: Record<string, boolean | "again">;
  resolve(task: string, keep: boolean): void;
  /** Functions operate on the latest selection. A comment or removal is relative to the rendered quote. */
  change(task: string, change: ((now: DraftParts) => DraftParts) | QuoteChange, requireStorage?: boolean): void;
  /** Takes away what went out with an instruction that was accepted. What was added since stays. */
  sent(task: string, gone: SentParts): void;
  /** Takes away all of these tasks for good. Their records were deleted. */
  forget(tasks: string[]): void;
}>()((set, get) => ({
  parts: stored() ?? {},
  conflicts: {},
  resolve: (task, keep) => {
    const local = unsaved.get(task);
    if (!local?.asked || wasDeleted(task)) return;
    if (!writingNow()) {
      // Two presses can wait behind one write. Neither accepts a newer
      // question, or discards typing that followed the press.
      const { asked } = local;
      const mine = get().parts[task];
      return void writing(() => {
        if (unsaved.get(task) === local && local.asked === asked && get().parts[task] === mine)
          get().resolve(task, keep);
      });
    }
    const all = stored();
    if (!all) return;
    const shared = all[task] ?? NONE;
    if (!same(shared, local.asked)) {
      local.asked = shared;
      set({ conflicts: { ...get().conflicts, [task]: "again" } });
      return;
    }
    const next = keep ? recovered(shared, local.base, get().parts[task]) : shared;
    if (!same(shared, next) && !store(withOwn(all, task, next))) return;
    unsaved.delete(task);
    set({ parts: withOwn(get().parts, task, next), conflicts: { ...get().conflicts, [task]: false } });
  },
  change: (task, change, requireStorage) => {
    if (wasDeleted(task)) return;
    if (requireStorage && !writingNow()) return void writing(() => get().change(task, change, true));
    const held = get().parts;
    const all = stored();
    const current = held[task] ?? NONE;
    const mine = typeof change === "function" ? current : stageQuote(task, current, change);
    const local = unsaved.get(task);
    const shared = (all ?? held)[task] ?? NONE;
    // Keep the original base and this window's changes separate from the other
    // window's additions while the question is open.
    let now = all ? shared : mine;
    if (all && local && !local.asked) {
      now = recovered(shared, local.base, mine, () => {
        local.asked = shared;
      });
    }
    if (local?.asked) {
      now = mine;
      if (!get().conflicts[task]) set({ conflicts: { ...get().conflicts, [task]: true } });
    }
    const { images, pending, quotes } = typeof change === "function" ? change(now) : now;
    const next = { images, pending, quotes };
    if (!same(next, now) || local) {
      if (!local?.asked && all && (same(next, shared) || (writingNow() && store(withOwn(all, task, next)))))
        unsaved.delete(task);
      else if (requireStorage) return;
      else if (!local?.asked) unsaved.set(task, { base: all ? shared : (local?.base ?? shared) });
    }
    if (!same(next, held[task])) set({ parts: withOwn(held, task, next) });
    else if (local && !unsaved.has(task)) draftSaved(task);
    // A controlled text area must see its edit immediately. Reconcile that
    // change over the latest shared selection once the lock is granted.
    if (!writingNow() && all && unsaved.has(task) && !local?.asked)
      void writing(() => get().change(task, (now) => now));
  },
  sent: (task, gone) => get().change(task, (now) => withoutSent(now, gone)),
  forget: (tasks) => {
    const gone = new Set(tasks);
    markDeleted(tasks);
    for (const task of gone) unsaved.delete(task);
    void writing(() => {
      const all = stored();
      if (all && tasks.some((task) => task in all)) store(without(all, gone));
    });
    set({ parts: without(get().parts, gone) });
  },
}));

export const partsOf = (task: string): DraftParts => useParts.getState().parts[task] ?? NONE;
export const unsavedParts = (task: string) => unsaved.has(task);

/** Drop the shared request number only after its particular images and quote
 * versions have left the persistent selection. Newer edits stay. */
export function settleParts(task: string, sent: SentParts, consumeText: () => boolean) {
  const before = storedParts(task);
  if (!before) return false;
  useParts.getState().change(task, (now) => withoutSent(now, sent), true);
  const all = stored();
  const now = all?.[task] ?? NONE;
  if (all && same(now, withoutSent(now, sent)) && consumeText()) return true;
  // The text and its selection use different keys. Restore the selection
  // before releasing the lock if the second write or verification failed.
  if (!same(before, partsOf(task))) useParts.getState().change(task, () => before);
  return false;
}

/** A restored image that exists only in memory still needs its recovery copy. */
export function persistedImages(task: string, ids: string[]) {
  const saved = stored()?.[task]?.images;
  return ids.every((id) => saved?.some((image) => image.id === id));
}

/** A local fallback must never consume a receipt shared by all windows. */
export function savedChildAnswer(task: string, quote: Quote) {
  return !!stored()?.[task]?.quotes.some((q) => sameChildAnswer(q, quote));
}

/** A local recovery alone would leave the daemon's row exposed to cleanup in another window. */
export function reserveImage(task: string, id: string, name: string): boolean {
  useParts.getState().change(
    task,
    (now) =>
      now.pending.some((p) => p.id === id)
        ? now
        : {
            ...now,
            pending: [...now.pending, { id, name }],
          },
    true,
  );
  return !!stored()?.[task]?.pending.some((p) => p.id === id);
}

/** Read after the list from the daemon arrives. A failed read is not an empty draft. */
export function storedParts(task: string): DraftParts | undefined {
  const all = stored();
  if (!all) return;
  const local = unsaved.get(task);
  const shared = all[task] ?? NONE;
  return local ? recovered(shared, local.base, partsOf(task)) : shared;
}

/** The tasks something is kept for here or in the storage. */
export const partTasks = (): string[] => [useParts.getState().parts, stored() ?? {}].flatMap((all) => Object.keys(all));

// A window takes over a change only while it holds what was stored before: what was put in here wins.
window.addEventListener("storage", (event) => {
  if (event.key !== KEY) return;
  const before = parsed(event.oldValue) ?? {};
  const after = parsed(event.newValue) ?? {};
  let { parts } = useParts.getState();
  for (const task of new Set([...Object.keys(before), ...Object.keys(after)])) {
    if (wasDeleted(task) || same(before[task], after[task])) continue;
    if (unsaved.has(task) || !same(parts[task], before[task])) {
      // The selection stays local, but only stored images cover a recovery copy.
      const was = before[task]?.images ?? NONE.images;
      const now = after[task]?.images ?? NONE.images;
      if (was.length !== now.length || was.some((image, i) => image.id !== now[i]?.id)) draftSaved(task);
      continue;
    }
    parts = withOwn(parts, task, after[task] ?? NONE);
  }
  if (parts !== useParts.getState().parts) useParts.setState({ parts });
});

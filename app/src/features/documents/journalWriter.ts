import type { DocKey } from "../../rpc/gen/rpc";
import {
  entrySeq,
  keyId,
  movedKey,
  type OfflineEntry,
  type OfflineJournal,
  pendingDrop,
  type Stored,
  sameEntry,
  serialByKey,
  type Tombstone,
} from "./offlineJournal";

export { sameEntry } from "./offlineJournal";

function afterDrop(entry: OfflineEntry) {
  if (entry.kind === "tombstone") return undefined;
  const { pendingDrop: _acknowledged, ...draft } = entry;
  return draft;
}

/** A renderer may replace only its own last write or the exact recovery snapshot it claimed.
 * Sequences alone cannot order drafts from independent lease sessions. */
export function journalWriter(journal: OfflineJournal) {
  const known = new Map<string, Stored>();
  // A rename waits for earlier operations under either path, then holds later ones until ownership catches up.
  const pending = new Map<Promise<unknown>, DocKey>();
  const moves = new Map<Promise<unknown>, (key: DocKey) => boolean>();
  const order = serialByKey();
  function track<T, V>(map: Map<Promise<unknown>, V>, task: Promise<T>, value: V) {
    map.set(task, value);
    const clear = () => map.delete(task);
    void task.then(clear, clear);
    return task;
  }
  function serial<T>(key: DocKey, run: () => Promise<T>) {
    const before = [...moves].flatMap(([work, affects]) => (affects(key) ? [work] : []));
    const task = order(keyId(key), before.length ? () => Promise.allSettled(before).then(run) : run);
    return track(pending, task, key);
  }
  const write = async (key: DocKey, entry: OfflineEntry, allow: (current: OfflineEntry | undefined) => boolean) => {
    const id = keyId(key);
    const expected = known.get(id)?.entry;
    const previous = pendingDrop(expected);
    const next = entry.kind === "draft" && !entry.pendingDrop && previous ? { ...entry, pendingDrop: previous } : entry;
    const swap = async (before: OfflineEntry | undefined, value: OfflineEntry) => {
      const written = await journal.putIf(key, value, (stored) => sameEntry(stored, before) && allow(stored));
      if (written) known.set(id, { key, entry: value });
      return written;
    };
    if (await swap(expected, next)) return true;
    // A peer may have confirmed this exact drop. Accept only removal of that marker,
    // never different text, a different base or sequence, or a replacement drop.
    return !!expected && !!previous && swap(afterDrop(expected), entry);
  };
  return {
    /** Serialize the observation with our writes. Only the first lease offers a stored draft for review.
     * Reclaim can forget a removed snapshot, never adopt another window's replacement. */
    readClaim(key: DocKey, first: () => boolean | undefined) {
      const id = keyId(key);
      return serial(key, async () => {
        const entry = await journal.get(key).then(
          (value) => value ?? null,
          () => undefined,
        );
        const initial = first();
        if (initial === undefined) return;
        if (initial && entry) known.set(id, { key, entry });
        else if (initial || entry === null) known.delete(id);
        return entry;
      });
    },
    put(key: DocKey, entry: OfflineEntry, allow: (current: OfflineEntry | undefined) => boolean) {
      return serial(key, () => write(key, entry, allow));
    },
    /** Keep the existing text if this drop targets only the other draft in a comparison. */
    markDrop(key: DocKey, marker: Tombstone) {
      return serial(key, async () => {
        const current = known.get(keyId(key))?.entry;
        const keep = current?.kind === "draft" && current.seq > marker.dropUpto;
        const next = keep ? { ...current, pendingDrop: marker } : marker;
        const written = await write(key, next, (stored) => keep || !stored || entrySeq(stored) <= marker.dropUpto);
        return written ? next : undefined;
      });
    },
    drop(key: DocKey, expected: OfflineEntry) {
      const id = keyId(key);
      return serial(key, async () => {
        const draft = afterDrop(expected);
        const matches = (stored: OfflineEntry | undefined) => sameEntry(stored, expected);
        const cleared = draft ? await journal.putIf(key, draft, matches) : await journal.dropIf(key, matches);
        if (cleared && (!draft || matches(known.get(id)?.entry))) {
          if (draft) known.set(id, { key, entry: draft });
          else known.delete(id);
        }
        return cleared;
      });
    },
    move(from: DocKey, to: DocKey) {
      const rekey = (key: DocKey) => movedKey(key, from, to);
      const affects = (key: DocKey) => !!rekey(key) || !!movedKey(key, to, from);
      const before = [...moves.keys(), ...[...pending].flatMap(([work, key]) => (affects(key) ? [work] : []))];
      const task = Promise.allSettled(before).then(async () => {
        if (keyId(from) === keyId(to)) return [];
        // The file has moved even if its device journal cannot. Permission from a previous
        // session at the destination can never pass to the arriving document.
        for (const [id, { key }] of known) if (movedKey(key, to, from)) known.delete(id);
        const results = await journal.move(rekey, known.values());
        for (const { key, entry, to, status } of results) {
          if (status !== "moved" || !sameEntry(known.get(keyId(key))?.entry, entry)) continue;
          known.delete(keyId(key));
          known.set(keyId(to), { key: to, entry });
        }
        return results.filter(({ status }) => status === "conflict");
      });
      return track(moves, task, affects);
    },
  };
}

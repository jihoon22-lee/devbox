import type { DocKey } from "../../rpc/gen/rpc";
import {
  entrySeq,
  keyId,
  type OfflineEntry,
  type OfflineJournal,
  pendingDrop,
  serialByKey,
  type Tombstone,
} from "./offlineJournal";

export const sameEntry = (a: OfflineEntry | undefined, b: OfflineEntry | undefined) =>
  JSON.stringify(a) === JSON.stringify(b);

function afterDrop(entry: OfflineEntry) {
  if (entry.kind === "tombstone") return undefined;
  const { pendingDrop: _acknowledged, ...draft } = entry;
  return draft;
}

/** A renderer may replace only its own last write or the exact recovery snapshot it claimed.
 * Sequences alone cannot order drafts from independent lease sessions. */
export function journalWriter(journal: OfflineJournal) {
  const known = new Map<string, OfflineEntry>();
  // Ownership and its conditional write must advance together, including a rapid discard + save.
  const serial = serialByKey();
  const write = async (key: DocKey, entry: OfflineEntry, allow: (current: OfflineEntry | undefined) => boolean) => {
    const id = keyId(key);
    const expected = known.get(id);
    const previous = pendingDrop(expected);
    const next = entry.kind === "draft" && !entry.pendingDrop && previous ? { ...entry, pendingDrop: previous } : entry;
    const swap = async (before: OfflineEntry | undefined, value: OfflineEntry) => {
      const written = await journal.putIf(key, value, (stored) => sameEntry(stored, before) && allow(stored));
      if (written) known.set(id, value);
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
      return serial(id, async () => {
        const entry = await journal.get(key).then(
          (value) => value ?? null,
          () => undefined,
        );
        const initial = first();
        if (initial === undefined) return;
        if (initial && entry) known.set(id, entry);
        else if (initial || entry === null) known.delete(id);
        return entry;
      });
    },
    put(key: DocKey, entry: OfflineEntry, allow: (current: OfflineEntry | undefined) => boolean) {
      return serial(keyId(key), () => write(key, entry, allow));
    },
    /** Keep the existing text if this drop targets only the other draft in a comparison. */
    markDrop(key: DocKey, marker: Tombstone) {
      return serial(keyId(key), async () => {
        const current = known.get(keyId(key));
        const keep = current?.kind === "draft" && current.seq > marker.dropUpto;
        const next = keep ? { ...current, pendingDrop: marker } : marker;
        const written = await write(key, next, (stored) => keep || !stored || entrySeq(stored) <= marker.dropUpto);
        return written ? next : undefined;
      });
    },
    drop(key: DocKey, expected: OfflineEntry) {
      const id = keyId(key);
      return serial(id, async () => {
        const draft = afterDrop(expected);
        const matches = (stored: OfflineEntry | undefined) => sameEntry(stored, expected);
        const cleared = draft ? await journal.putIf(key, draft, matches) : await journal.dropIf(key, matches);
        if (cleared && (!draft || matches(known.get(id)))) {
          if (draft) known.set(id, draft);
          else known.delete(id);
        }
        return cleared;
      });
    },
    move(from: DocKey, to: DocKey) {
      const entry = known.get(keyId(from));
      known.delete(keyId(from));
      if (entry) known.set(keyId(to), entry);
    },
  };
}

import { createStore, entries, get, set, type UseStore } from "idb-keyval";
import type { DiskRev, DocKey, DropJournal } from "../../rpc/gen/rpc";

export type DropOrigins = Pick<DropJournal, "origin" | "pendingOrigin">;
export type Tombstone = DropOrigins & { kind: "tombstone"; dropUpto: number };

/** A retained local draft can coexist with a pending discard of a different daemon draft. */
export type OfflineEntry =
  | { kind: "draft"; seq: number; baseRev: DiskRev | null; text: string; pendingDrop?: Tombstone }
  | Tombstone;

export const pendingDrop = (entry?: OfflineEntry) => (entry?.kind === "draft" ? entry.pendingDrop : entry);

export interface OfflineJournal {
  put(key: DocKey, entry: OfflineEntry): Promise<void>;
  /** Writes `entry` only when `replace(existing)` allows it, in one step with the read. */
  putIf(key: DocKey, entry: OfflineEntry, replace: (existing: OfflineEntry | undefined) => boolean): Promise<boolean>;
  get(key: DocKey): Promise<OfflineEntry | undefined>;
  /** Removes the entry only when its seq (or a tombstone's `dropUpto`) is at or below `uptoSeq`. */
  drop(key: DocKey, uptoSeq: number): Promise<void>;
  dropIf(key: DocKey, replace: (existing: OfflineEntry | undefined) => boolean): Promise<boolean>;
  list(): Promise<Stored[]>;
  /** Check both paths and commit each rename as a unit. Known snapshots include moves already made by a peer. */
  move(rekey: (key: DocKey) => DocKey | undefined, known?: Iterable<Stored>): Promise<JournalMove[]>;
}

export const keyId = (key: DocKey) => JSON.stringify([key.root, key.path]);
export const entrySeq = (entry: OfflineEntry) => (entry.kind === "draft" ? entry.seq : entry.dropUpto);

const under = (key: DocKey, folder: DocKey) =>
  key.root === folder.root && (key.path === folder.path || key.path.startsWith(`${folder.path}/`));
/** `key` moved with `from` → `to` (a file, or a folder and everything below it). */
export function movedKey(key: DocKey, from: DocKey, to: DocKey): DocKey | undefined {
  return under(key, from) ? { root: to.root, path: to.path + key.path.slice(from.path.length) } : undefined;
}

export const sameEntry = (a: OfflineEntry | undefined, b: OfflineEntry | undefined) =>
  a === b || JSON.stringify(a) === JSON.stringify(b);

export type Stored = { key: DocKey; entry: OfflineEntry };
export type JournalMove = Stored & { to: DocKey; status: "moved" | "conflict" | "gone" };

type Change = (rows: Map<string, Stored | undefined>) => void;

function apply(
  ids: string[],
  before: (Stored | undefined)[],
  change: Change,
  write: (id: string, next?: Stored) => void,
) {
  const rows = new Map(ids.map((id, i) => [id, before[i]]));
  change(rows);
  ids.forEach((id, i) => {
    const next = rows.get(id);
    if (next !== before[i]) write(id, next);
  });
}

interface Backend {
  get(id: string): Promise<Stored | undefined>;
  set(id: string, value: Stored): Promise<void>;
  all(): Promise<Stored[]>;
  update(ids: string[], change: Change): Promise<void>;
}

/** Serialize one document's operations without blocking any other document. */
export function serialByKey() {
  const chains = new Map<string, Promise<unknown>>();
  return <T>(key: string | string[], task: () => Promise<T>): Promise<T> => {
    const ids = typeof key === "string" ? [key] : key;
    const before =
      typeof key === "string" ? (chains.get(key) ?? Promise.resolve()) : Promise.all(ids.map((id) => chains.get(id)));
    const next = before.then(task, task);
    const settled = next.catch(() => {});
    for (const id of ids) chains.set(id, settled);
    void settled.then(() => {
      for (const id of ids) if (chains.get(id) === settled) chains.delete(id);
    });
    return next;
  };
}

function journalOver(backend: Backend): OfflineJournal {
  const serial = serialByKey();
  let moves = Promise.resolve();
  const update = (id: string, change: (value: Stored | undefined) => Stored | undefined) =>
    backend.update([id], (rows) => rows.set(id, change(rows.get(id))));
  const journal: OfflineJournal = {
    put: (key, entry) => serial(keyId(key), () => backend.set(keyId(key), { key, entry })),
    putIf: (key, entry, replace) =>
      serial(keyId(key), async () => {
        let written = false;
        await update(keyId(key), (stored) => {
          if (!replace(stored?.entry)) return stored;
          written = true;
          return { key, entry };
        });
        return written;
      }),
    get: (key) => serial(keyId(key), async () => (await backend.get(keyId(key)))?.entry),
    drop: (key, uptoSeq) =>
      serial(keyId(key), async () => {
        await update(keyId(key), (stored) => (stored && entrySeq(stored.entry) <= uptoSeq ? undefined : stored));
      }),
    dropIf: (key, replace) =>
      serial(keyId(key), async () => {
        let removed = false;
        await update(keyId(key), (stored) => {
          if (!replace(stored?.entry)) return stored;
          removed = true;
          return undefined;
        });
        return removed;
      }),
    list: async () => backend.all(),
    // The next rename must enumerate after the previous one has committed.
    move: (rekey, known) => {
      const run = moves.then(() => moveAll(rekey, known));
      // Hold the order only. The result may contain a folder's worth of draft text.
      moves = run.then(
        () => {},
        () => {},
      );
      return run;
    },
  };
  async function moveAll(rekey: (key: DocKey) => DocKey | undefined, known?: Iterable<Stored>) {
    const snapshots = new Map((await backend.all()).map((stored) => [keyId(stored.key), stored]));
    for (const stored of known ?? []) snapshots.set(keyId(stored.key), stored);
    const pairs = [...snapshots.values()].flatMap(({ key, entry }) => {
      const to = rekey(key);
      return to && keyId(to) !== keyId(key) ? [{ key, entry, to }] : [];
    });
    if (!pairs.length) return [];
    const ids = [...new Set(pairs.flatMap(({ key, to }) => [keyId(to), keyId(key)]))];
    return serial(ids, async () => {
      const results: JournalMove[] = [];
      await backend.update(ids, (rows) => {
        for (const pair of pairs) {
          const { key, entry, to } = pair;
          const source = rows.get(keyId(key));
          const target = rows.get(keyId(to));
          // Only a missing source can mean a peer already completed this move. Two occupied
          // paths are independent, even when their current contents and sequence match.
          if (!source) results.push({ ...pair, status: sameEntry(target?.entry, entry) ? "moved" : "gone" });
          else if (target || !sameEntry(source.entry, entry))
            results.push({ ...pair, entry: source.entry, status: "conflict" });
          else {
            rows.set(keyId(to), { key: to, entry });
            rows.delete(keyId(key));
            results.push({ ...pair, status: "moved" });
          }
        }
      });
      return results;
    });
  }
  return journal;
}

/** In-memory journal for tests and for environments without IndexedDB. */
export function memoryJournal(): OfflineJournal {
  const map = new Map<string, Stored>();
  return journalOver({
    get: async (id) => map.get(id),
    set: async (id, value) => {
      map.set(id, value);
    },
    all: async () => [...map.values()],
    update: async (ids, change) => {
      apply(
        ids,
        ids.map((id) => map.get(id)),
        change,
        (id, next) => {
          if (next) map.set(id, next);
          else map.delete(id);
        },
      );
    },
  });
}

/** IndexedDB journal (latest entry per document). The database opens on first use. */
export function indexedDbJournal(): OfflineJournal {
  let store: UseStore | undefined;
  const db = () => {
    store ??= createStore("devbox-documents", "journal");
    return store;
  };
  return journalOver({
    get: (id) => get<Stored>(id, db()),
    set: (id, value) => set(id, value, db()),
    all: async () => (await entries<string, Stored>(db())).map(([, value]) => value),
    // The read and conditional write share one readwrite transaction across renderers.
    update: (ids, change) =>
      db()(
        "readwrite",
        (objectStore) =>
          new Promise<void>((resolve, reject) => {
            const transaction = objectStore.transaction;
            transaction.oncomplete = () => resolve();
            transaction.onabort = transaction.onerror = () => reject(transaction.error);
            const requests = ids.map((id) => objectStore.get(id));
            // Requests in a transaction finish in order. Issue the writes before returning to the event loop.
            requests.at(-1)!.onsuccess = () => {
              try {
                apply(
                  ids,
                  requests.map((request) => request.result),
                  change,
                  (id, next) => {
                    if (next) objectStore.put(next, id);
                    else objectStore.delete(id);
                  },
                );
              } catch {
                transaction.abort();
              }
            };
          }),
      ),
  });
}

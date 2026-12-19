import { createStore, del, entries, get, set, type UseStore } from "idb-keyval";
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
  list(): Promise<{ key: DocKey; entry: OfflineEntry }[]>;
  /** Re-keys every entry `rekey` maps (a rename), each read and moved inside its key's queue. */
  move(rekey: (key: DocKey) => DocKey | undefined): Promise<void>;
}

export const keyId = (key: DocKey) => JSON.stringify([key.root, key.path]);
export const entrySeq = (entry: OfflineEntry) => (entry.kind === "draft" ? entry.seq : entry.dropUpto);

type Stored = { key: DocKey; entry: OfflineEntry };
interface Backend {
  get(id: string): Promise<Stored | undefined>;
  set(id: string, value: Stored): Promise<void>;
  del(id: string): Promise<void>;
  all(): Promise<Stored[]>;
  update(id: string, change: (value: Stored | undefined) => Stored | undefined): Promise<void>;
}

/** Serialize one document's operations without blocking any other document. */
export function serialByKey() {
  const chains = new Map<string, Promise<unknown>>();
  return <T>(id: string, task: () => Promise<T>): Promise<T> => {
    const next = (chains.get(id) ?? Promise.resolve()).then(task, task);
    const settled = next.catch(() => {});
    chains.set(id, settled);
    void settled.then(() => {
      if (chains.get(id) === settled) chains.delete(id);
    });
    return next;
  };
}

function journalOver(backend: Backend): OfflineJournal {
  const serial = serialByKey();
  let moves: Promise<unknown> = Promise.resolve();
  const journal: OfflineJournal = {
    put: (key, entry) => serial(keyId(key), () => backend.set(keyId(key), { key, entry })),
    putIf: (key, entry, replace) =>
      serial(keyId(key), async () => {
        let written = false;
        await backend.update(keyId(key), (stored) => {
          if (!replace(stored?.entry)) return stored;
          written = true;
          return { key, entry };
        });
        return written;
      }),
    get: (key) => serial(keyId(key), async () => (await backend.get(keyId(key)))?.entry),
    drop: (key, uptoSeq) =>
      serial(keyId(key), async () => {
        await backend.update(keyId(key), (stored) =>
          stored && entrySeq(stored.entry) <= uptoSeq ? undefined : stored,
        );
      }),
    dropIf: (key, replace) =>
      serial(keyId(key), async () => {
        let removed = false;
        await backend.update(keyId(key), (stored) => {
          if (!replace(stored?.entry)) return stored;
          removed = true;
          return undefined;
        });
        return removed;
      }),
    list: async () => backend.all(),
    // Moves run one at a time: a move holds its source key's queue while it waits on the target's,
    // so two concurrent moves in opposite directions could otherwise wait on each other.
    move: (rekey) => {
      const run = moves.then(() => moveAll(rekey));
      moves = run.catch(() => {});
      return run;
    },
  };
  async function moveAll(rekey: (key: DocKey) => DocKey | undefined) {
    for (const { key } of await backend.all()) {
      const to = rekey(key);
      // A key mapped onto itself would wait on its own queue.
      if (!to || keyId(to) === keyId(key)) continue;
      await serial(keyId(key), async () => {
        const stored = await backend.get(keyId(key));
        if (!stored) return;
        await serial(keyId(to), async () => {
          const existing = (await backend.get(keyId(to)))?.entry;
          if (!existing || entrySeq(existing) < entrySeq(stored.entry))
            await backend.set(keyId(to), { key: to, entry: stored.entry });
        });
        await backend.del(keyId(key));
      });
    }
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
    del: async (id) => {
      map.delete(id);
    },
    all: async () => [...map.values()],
    update: async (id, change) => {
      const next = change(map.get(id));
      if (next) map.set(id, next);
      else map.delete(id);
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
    del: (id) => del(id, db()),
    all: async () => (await entries<string, Stored>(db())).map(([, value]) => value),
    // The read and conditional write share one readwrite transaction across renderers.
    update: (id, change) =>
      db()(
        "readwrite",
        (objectStore) =>
          new Promise<void>((resolve, reject) => {
            const transaction = objectStore.transaction;
            transaction.oncomplete = () => resolve();
            transaction.onabort = transaction.onerror = () => reject(transaction.error);
            const request = objectStore.get(id);
            request.onsuccess = () => {
              try {
                const next = change(request.result as Stored | undefined);
                if (next) objectStore.put(next, id);
                else objectStore.delete(id);
              } catch {
                transaction.abort();
              }
            };
          }),
      ),
  });
}

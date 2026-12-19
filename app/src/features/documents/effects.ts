import { type ErrorCode, RpcError } from "../../rpc/client";
import type { DiskRev, DocKey, LeaseLoss } from "../../rpc/gen/rpc";
import { durableClose } from "./durableClose";
import { journalWriter } from "./journalWriter";
import type { Doc, DocEvent, Effect } from "./machine";
import { entrySeq, keyId, type OfflineEntry, type OfflineJournal, pendingDrop, type Tombstone } from "./offlineJournal";
import type { DocumentsClient } from "./store";

export interface Timers {
  set(run: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}
export const browserTimers: Timers = {
  set: (run, ms) => setTimeout(run, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

export interface SavedDocument {
  id: string;
  leaseId: string;
  seq: number;
  text: string;
}

export interface EffectDeps {
  client: DocumentsClient;
  journal: OfflineJournal;
  windowId: string;
  timers: Timers;
  dispatch(id: string, event: DocEvent): void;
  acceptsOffline(id: string): boolean | undefined;
  applyText(id: string, text: string): void;
  saved?(ack: SavedDocument): void;
}

const codeOf = (error: unknown): ErrorCode => (error instanceof RpcError ? error.code : "internal");
const detailOf = (error: unknown): Record<string, unknown> =>
  error instanceof RpcError && error.detail && typeof error.detail === "object"
    ? (error.detail as Record<string, unknown>)
    : {};
const reasonOf = (error: unknown): LeaseLoss | undefined => {
  const reason = detailOf(error).reason;
  return reason === "taken" || reason === "expired" ? reason : undefined;
};
const isRev = (v: unknown): v is DiskRev => {
  const r = v as Partial<DiskRev> | null;
  return (
    !!r &&
    typeof r === "object" &&
    typeof r.hash === "string" &&
    typeof r.size === "number" &&
    typeof r.mtimeNs === "string" &&
    typeof r.ino === "string"
  );
};
const revOf = (error: unknown): DiskRev | null => {
  const rev = detailOf(error).rev;
  return isRev(rev) ? rev : null;
};
const under = (key: DocKey, folder: DocKey) =>
  key.root === folder.root && (key.path === folder.path || key.path.startsWith(`${folder.path}/`));
/** `key` moved with `from` → `to` (a file, or a folder and everything below it). */
export function movedKey(key: DocKey, from: DocKey, to: DocKey): DocKey | undefined {
  return under(key, from) ? { root: to.root, path: to.path + key.path.slice(from.path.length) } : undefined;
}

/** Runs reducer effects against the daemon and this device's journal, feeding results back as events. */
export function createEffectRunner(deps: EffectDeps) {
  const { client, journal, timers, dispatch } = deps;
  const writer = journalWriter(journal);
  const journalTimers = new Map<string, unknown>();
  const saveTimers = new Map<string, unknown>();
  type Owners = string | string[] | undefined;
  const pending = new Map<Promise<unknown>, Owners>();
  let connectionId = Symbol();
  // A lease can be revoked before its claim reply or the device read reaches the store.
  const claims = new Map<string, Set<string>>();
  let replaying: Promise<Map<string, Promise<void>>> | undefined;
  const track = (work: Promise<unknown>, owners?: Owners) => {
    pending.set(work, owners);
    void work.finally(() => pending.delete(work));
  };

  async function claim(id: string, e: Effect & { type: "claim" }, moved?: Promise<void>): Promise<void> {
    const lost = new Set<string>();
    claims.set(id, lost);
    const current = () => claims.get(id) === lost;
    try {
      if (moved) await moved;
      if (replaying) await (await replaying).get(keyId(e.key));
      if (!current()) return;
      const params = { key: e.key, policy: e.policy, windowId: deps.windowId };
      const claimed = await client.call(e.take ? "documents.take" : "documents.claim", params);
      const revoked = () => !!claimed.leaseId && lost.has(claimed.leaseId);
      const active = () => current() && !revoked();
      // Read after the handoff. A failed read cannot prove that a peer removed the old recovery.
      const offline =
        claimed.leaseId && active()
          ? await writer.readClaim(e.key, () => (active() ? deps.acceptsOffline(id) : undefined))
          : undefined;
      if (!current()) return;
      // Observe the successor without taking its lease back.
      if (revoked()) return claim(id, { ...e, take: false });
      dispatch(id, { type: "claimed", claimed, offline });
    } catch (error) {
      if (current()) dispatch(id, { type: "claimFailed", code: codeOf(error) });
    } finally {
      if (current()) claims.delete(id);
    }
  }

  /** Persist the decision before dropping the daemon draft, retaining a newer local copy (AR-F13). */
  async function dropBoth({ key, uptoSeq, leaseId, origin, pendingOrigin }: Effect & { type: "journalDrop" }) {
    const marker: Tombstone = { kind: "tombstone", dropUpto: uptoSeq, origin, pendingOrigin };
    let recorded: OfflineEntry | undefined;
    try {
      recorded = await writer.markDrop(key, marker);
    } catch {
      // Without IndexedDB still attempt the conditional drop on the daemon.
    }
    await daemonDrop(key, marker, recorded, leaseId);
  }

  async function daemonDrop(key: DocKey, marker: Tombstone, recorded?: OfflineEntry, leaseId?: string) {
    const { dropUpto: uptoSeq, origin, pendingOrigin } = marker;
    // An old sequence-only tombstone cannot authorize deleting an unseen draft after upgrade.
    if (leaseId || origin || pendingOrigin) {
      try {
        await client.call("documents.journal_drop", { key, uptoSeq, leaseId, origin, pendingOrigin });
      } catch {
        // Even a lease transfer can leave the same draft behind. Retry only its named origins.
        return;
      }
    }
    if (recorded) await writer.drop(key, recorded).catch(() => undefined);
  }

  async function keepOffline(e: Effect & { type: "offlineJournal" }) {
    try {
      const draft = { kind: "draft", seq: e.seq, baseRev: e.baseRev, text: e.text } as const;
      await writer.put(e.key, draft, (existing) => !existing || entrySeq(existing) < e.seq);
    } catch {
      // The edit stays in the open buffer; the daemon journal is retried on the next tick.
    }
  }

  async function perform(id: string, e: Effect): Promise<void> {
    switch (e.type) {
      case "claim":
        return claim(id, e);
      case "release":
        await client.call("documents.release", { leaseId: e.leaseId }).catch(() => undefined);
        return;
      case "save":
        // An explicit save consumes the current debounce. Keep the journal timer
        // so a failed write can still leave a recoverable draft.
        if (saveTimers.has(id)) {
          timers.clear(saveTimers.get(id));
          saveTimers.delete(id);
        }
        try {
          const { rev } = await client.call("documents.save", {
            leaseId: e.leaseId,
            seq: e.seq,
            baseRev: e.baseRev,
            expect: e.expect,
            text: e.text,
          });
          dispatch(id, { type: "saveOk", rev, leaseId: e.leaseId });
          // A subscriber cannot turn an acknowledged disk write into saveFailed.
          try {
            deps.saved?.({ id, leaseId: e.leaseId, seq: e.seq, text: e.text });
          } catch {
            // No protocol body or listener exception is logged.
          }
        } catch (error) {
          const code = codeOf(error);
          const rev = code === "documents.conflict" ? revOf(error) : undefined;
          dispatch(id, { type: "saveFailed", code, rev, reason: reasonOf(error), leaseId: e.leaseId });
        }
        return;
      case "journal":
        try {
          const { leaseId, seq, baseRev, text } = e;
          await client.call("documents.journal", { leaseId, seq, baseRev, text });
          dispatch(id, { type: "journalOk", seq: e.seq, leaseId: e.leaseId });
        } catch (error) {
          dispatch(id, {
            type: "journalFailed",
            seq: e.seq,
            code: codeOf(error),
            reason: reasonOf(error),
            leaseId: e.leaseId,
          });
        }
        return;
      case "journalRead":
        try {
          const j = await client.call("documents.journal_read", { leaseId: e.leaseId });
          dispatch(id, { type: "journalLoaded", leaseId: e.leaseId, ...j });
        } catch {
          // Recovering stays; the user can still discard the unreadable draft.
        }
        return;
      case "journalDrop":
        return dropBoth(e);
      case "replayDrop":
        return daemonDrop(e.key, e.marker, e.entry, e.leaseId);
      case "offlineJournal":
        return keepOffline(e);
      case "readDisk":
        try {
          const disk = await client.call("documents.read", { key: e.key, policy: e.policy });
          dispatch(id, { type: "diskLoaded", rev: disk.rev, text: disk.text, readOnly: disk.readOnly });
        } catch {
          // The next change event or reconnect reads again.
        }
        return;
      case "applyText":
        deps.applyText(id, e.text);
        return;
      case "scheduleJournal":
        if (!journalTimers.has(id))
          journalTimers.set(
            id,
            timers.set(() => {
              journalTimers.delete(id);
              dispatch(id, { type: "journalTick" });
            }, e.ms),
          );
        return;
      case "scheduleSave":
        timers.clear(saveTimers.get(id));
        saveTimers.set(
          id,
          timers.set(() => {
            saveTimers.delete(id);
            dispatch(id, { type: "saveTick" });
          }, e.ms),
        );
        return;
    }
  }

  return {
    durable: durableClose(client, journal, writer, (doc) => dispatch(doc.id, { type: "journalSubmitted" })),
    get connectionId() {
      return client.state === "ready" ? connectionId : undefined;
    },
    cancelClaims() {
      connectionId = Symbol();
      claims.clear();
    },
    leaseLost(id: string, leaseId: string) {
      claims.get(id)?.add(leaseId);
    },
    async stillLeased(leaseId: string) {
      try {
        const { lost } = await client.call("documents.renew", { leaseIds: [leaseId] });
        return !lost.includes(leaseId);
      } catch {
        return false;
      }
    },
    renew(leased: { id: string; leaseId: string }[]) {
      if (!leased.length || client.state !== "ready") return;
      const leaseIds = leased.map((d) => d.leaseId);
      track(
        client.call("documents.renew", { leaseIds }).then(
          ({ lost }) => {
            for (const { id, leaseId } of leased) {
              if (lost.includes(leaseId)) dispatch(id, { type: "leaseLost", reason: "expired", leaseId });
            }
          },
          () => {},
        ),
        leased.map(({ id }) => id),
      );
    },
    moveClaim(doc: Doc, key: DocKey, moved: Promise<void>) {
      // Invalidate old-path lookups immediately. A rename preserves the daemon lease,
      // so recheck the new path after the device move without taking a successor's lease.
      if (claims.has(doc.id))
        track(claim(doc.id, { type: "claim", key, policy: doc.policy, take: false }, moved), doc.id);
    },
    run(id: string, effects: Effect[]) {
      for (const effect of effects) track(perform(id, effect), id);
    },
    /** Retries daemon drops that failed earlier; runs before any save after a reconnect. */
    async flushTombstones() {
      // A simultaneous open must observe the post-replay local snapshot. Do not block
      // unrelated documents on a slow daemon response.
      const batch = journal
        .list()
        .catch(() => [])
        .then((entries) => {
          const drops = new Map<string, Promise<void>>();
          for (const { key, entry } of entries) {
            const marker = pendingDrop(entry);
            if (marker) drops.set(keyId(key), daemonDrop(key, marker, entry));
          }
          return drops;
        });
      replaying = batch;
      await Promise.all((await batch).values());
      if (replaying === batch) replaying = undefined;
    },
    /** Carries this device's journal entries along a rename (CV-F03): new key first, then the old one goes. */
    async moveOffline(from: DocKey, to: DocKey) {
      await journal
        .move((key) => {
          const moved = movedKey(key, from, to);
          if (moved) writer.move(key, moved);
          return moved;
        })
        .catch(() => undefined);
    },
    track,
    cancel(id: string) {
      for (const map of [journalTimers, saveTimers]) {
        if (map.has(id)) timers.clear(map.get(id));
        map.delete(id);
      }
    },
    cancelAll() {
      this.cancelClaims();
      for (const id of new Set([...journalTimers.keys(), ...saveTimers.keys()])) this.cancel(id);
    },
    async settled(id?: string) {
      // Reconnect affects the whole session. Renewals and moves affect only their participants.
      while (pending.size) {
        const work = [...pending].flatMap(([task, owners]) => {
          const applies = !id || !owners || (typeof owners === "string" ? owners === id : owners.includes(id));
          return applies ? [task] : [];
        });
        if (!work.length) return;
        await Promise.allSettled(work);
      }
    },
  };
}
export type EffectRunner = ReturnType<typeof createEffectRunner>;

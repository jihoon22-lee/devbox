import { type ErrorCode, RpcError } from "../../rpc/client";
import type { DiskRev, DocKey, LeaseLoss } from "../../rpc/gen/rpc";
import { reopenAfterMove } from "./drafts";
import { durableClose } from "./durableClose";
import { journalWriter } from "./journalWriter";
import { type Doc, type DocEvent, type Effect, sameRev } from "./machine";
import {
  entrySeq,
  keyId,
  movedKey,
  type OfflineEntry,
  type OfflineJournal,
  pendingDrop,
  type Tombstone,
} from "./offlineJournal";
import type { DocumentsClient } from "./store";

/** A late handoff can overlap the sender's own recovery claim. */
export const noteHandoffTimeout = 3000;
export type NoteHandoffProgress = (status: "renewing" | "renewed" | "unconfirmed") => void | Promise<void>;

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

export type MoveIssue = { status: "conflict"; kept: DocKey[] } | { status: "failed"; read: () => Promise<DocKey[]> };

export interface EffectDeps {
  client: DocumentsClient;
  journal: OfflineJournal;
  windowId: string;
  timers: Timers;
  dispatch(id: string, event: DocEvent): void;
  acceptsOffline(id: string): boolean | undefined;
  applyText(id: string, text: string): void;
  saved?(ack: SavedDocument): void;
  moveIssue?(issue: MoveIssue): void;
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

export { movedKey };

/** Runs reducer effects against the daemon and this device's journal, feeding results back as events. */
export function createEffectRunner(deps: EffectDeps) {
  const { client, journal, timers, dispatch } = deps;
  const writer = journalWriter(journal);
  // A conflict action opens the old path as a new tab. Keep just the keys until
  // that tab confirms what is on the device, even if the toast has gone away.
  const retained = new Set<string>();
  const remember = (keys: DocKey[]) => {
    for (const key of keys) retained.add(keyId(key));
    return keys;
  };
  const journalTimers = new Map<string, unknown>();
  const saveTimers = new Map<string, unknown>();
  type Owners = string | string[] | undefined;
  const pending = new Map<Promise<unknown>, Owners>();
  let connectionId = Symbol();
  // A lease can be revoked before its claim reply or the device read reaches the store.
  type Refresh = { ready: Promise<void>; finish(): void; rev?: DiskRev | null };
  type Handoff = {
    expires: number;
    progress?: NoteHandoffProgress;
    current(): boolean;
    canRelease(key: DocKey): boolean;
    movedTo?: DocKey;
    refresh?: Refresh;
  };
  type Claim = { lost: Set<string>; handoff?: Handoff; superseded?: { leaseId?: string } };
  const claims = new Map<string, Claim>();
  // Only the latest outstanding disk query for this open document can publish a base.
  const reads = new Map<string, symbol>();
  let replaying: Promise<Map<string, Promise<void>>> | undefined;
  const track = (work: Promise<unknown>, owners?: Owners) => {
    pending.set(work, owners);
    void work.finally(() => pending.delete(work));
  };

  async function stillLeased(leaseId: string) {
    try {
      const { lost } = await client.call("documents.renew", { leaseIds: [leaseId] });
      return !lost.includes(leaseId);
    } catch {
      return false;
    }
  }

  async function claim(
    id: string,
    e: Effect & { type: "claim" },
    moved?: Promise<void>,
    handoff?: Handoff,
  ): Promise<void> {
    const lost = new Set<string>();
    const request: Claim = { lost, handoff };
    claims.set(id, request);
    const current = () => claims.get(id) === request;
    try {
      if (moved) await moved;
      if (replaying) await (await replaying).get(keyId(e.key));
      if (!current() || (handoff && !handoff.current())) return;
      let verifyBy = handoff ? Math.min(handoff.expires, Date.now() + noteHandoffTimeout) : Infinity;
      const params = { key: e.key, policy: e.policy, windowId: deps.windowId };
      const previousRead = reads.get(id);
      const claimed = await client.call(e.take ? "documents.take" : "documents.claim", params);
      const revoked = () => !!claimed.leaseId && lost.has(claimed.leaseId);
      const active = () => current() && !revoked();
      // Wait only for this claim's latest refresh. A newer disk read can also
      // start during the journal lookup, so validate both observations together.
      let offline: OfflineEntry | null | undefined;
      let refresh: Refresh | undefined;
      let renewed = false;
      while (claimed.leaseId && active()) {
        refresh = handoff?.refresh;
        if (refresh) await refresh.ready;
        if (!active() || (handoff && !handoff.current())) break;
        if (refresh !== handoff?.refresh) continue;
        offline = await writer.readClaim(e.key, () => (active() ? !handoff && deps.acceptsOffline(id) : undefined));
        if (!handoff || !active() || !handoff.current() || offline !== null) break;
        if (refresh !== handoff.refresh) continue;
        // A provisional lease isn't in the periodic renewal set yet. Check it
        // once, then recheck the latest disk and journal before enabling edits.
        const now = Date.now();
        if (now < verifyBy || renewed) break;
        // A renewal can take effect on the daemon well before its reply arrives.
        try {
          await handoff.progress?.("renewing");
        } catch {
          // Do not extend a lease beyond the sender's last known deadline.
          break;
        }
        if (!active() || !handoff.current()) break;
        renewed = await stillLeased(claimed.leaseId);
        if (!renewed) {
          verifyBy = 0;
          break;
        }
        handoff.progress?.("renewed");
        verifyBy = now + noteHandoffTimeout;
      }
      if (!current()) {
        // The transport can disconnect before the daemon cancels its owner token.
        if (claimed.leaseId && !revoked()) handoff?.progress?.("unconfirmed");
        return;
      }
      // A handoff is not permission to resolve a draft or follow a move. Return a
      // provisional lease if the target changed while the claim or device read ran.
      if (handoff) {
        if (!claimed.leaseId || revoked()) return;
        if (
          handoff.movedTo ||
          Date.now() >= verifyBy ||
          !handoff.current() ||
          (refresh && !sameRev(refresh.rev, claimed.rev)) ||
          keyId(claimed.key) !== keyId(e.key) ||
          claimed.readOnly ||
          !claimed.rev ||
          claimed.text === null ||
          claimed.journal ||
          offline !== null
        ) {
          if (handoff.canRelease(handoff.movedTo ?? e.key)) {
            try {
              await client.call("documents.release", { leaseId: claimed.leaseId });
            } catch {
              handoff.progress?.("unconfirmed");
            }
          }
          return;
        }
      }
      // Observe the successor without taking its lease back.
      if (revoked()) return claim(id, { ...e, take: false });
      // Opening and reconnecting can observe a change before we have a lease.
      // Never compare or retire a draft against that outdated disk snapshot.
      if (request.superseded) {
        if (
          !claimed.leaseId ||
          claimed.leaseId !== request.superseded.leaseId ||
          claimed.journal ||
          deps.acceptsOffline(id)
        )
          return claim(id, { ...e, take: false });
        // A journal refresh on our existing lease only needs fresh disk bytes.
        return dispatch(id, { type: "resync" });
      }
      const supersededRead = previousRead && reads.get(id) === previousRead;
      if (supersededRead) reads.delete(id);
      if (claimed.leaseId && !handoff && deps.acceptsOffline(id) && retained.has(keyId(e.key))) {
        if (offline === undefined) return dispatch(id, { type: "claimed", claimed, retained: true });
        retained.delete(keyId(e.key));
      }
      dispatch(id, { type: "claimed", claimed, offline });
      // A claim can preserve the local draft and still need the disk side of a conflict.
      if (supersededRead && current() && !reads.has(id)) dispatch(id, { type: "resync" });
    } catch (error) {
      if (handoff && !current()) handoff.progress?.("unconfirmed");
      if (current() && !handoff) dispatch(id, { type: "claimFailed", code: codeOf(error) });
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
      case "readDisk": {
        const request = Symbol();
        reads.set(id, request);
        const handoff = claims.get(id)?.handoff;
        let read: Refresh | undefined;
        if (handoff) {
          // Superseding a read wakes the waiter without waiting for a stale RPC.
          handoff.refresh?.finish();
          let finish!: () => void;
          const ready = new Promise<void>((resolve) => {
            finish = resolve;
          });
          read = { ready, finish };
          handoff.refresh = read;
        }
        try {
          const disk = await client.call("documents.read", { key: e.key, policy: e.policy });
          if (reads.get(id) !== request) return;
          if (handoff && (claims.get(id)?.handoff !== handoff || handoff.refresh !== read || handoff.movedTo)) return;
          if (read) read.rev = disk.text === null || disk.readOnly ? null : disk.rev;
          dispatch(id, { type: "diskLoaded", rev: disk.rev, text: disk.text, readOnly: disk.readOnly });
        } catch {
          // A failed refresh leaves its revision unknown and cannot confirm a handoff.
        } finally {
          if (reads.get(id) === request) reads.delete(id);
          read?.finish();
        }
        return;
      }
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
    durable: durableClose(client, journal, writer, (doc, seq) => dispatch(doc.id, { type: "journalSubmitted", seq })),
    get connectionId() {
      return client.state === "ready" ? connectionId : undefined;
    },
    cancelClaims() {
      connectionId = Symbol();
      reads.clear();
      for (const pending of claims.values()) pending.handoff?.refresh?.finish();
      claims.clear();
    },
    leaseLost(id: string, leaseId: string) {
      claims.get(id)?.lost.add(leaseId);
    },
    stillLeased,
    receivingHandoff(id: string) {
      return !!claims.get(id)?.handoff;
    },
    beforePublish(doc: Doc, event: DocEvent, next: Doc) {
      const request = claims.get(doc.id);
      if (next.state === "Closed") {
        reads.delete(doc.id);
        // The handoff still owns the return of a provisional lease.
        if (!request?.handoff) claims.delete(doc.id);
        return;
      }
      const saved = event.type === "saveOk" && next !== doc;
      // A revert to our current bytes may supersede a lookup without starting another.
      if (saved || event.type === "external") reads.delete(doc.id);
      if (
        request &&
        !request.handoff &&
        (saved || event.type === "external" || event.type === "diskLoaded" || event.type === "resync")
      ) {
        request.superseded = { leaseId: doc.leaseId };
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
      const refreshing = reads.delete(doc.id);
      const pending = claims.get(doc.id);
      if (pending?.handoff) {
        pending.handoff.movedTo = key;
        pending.handoff.refresh?.finish();
      } else if (pending || reopenAfterMove(doc)) {
        track(claim(doc.id, { type: "claim", key, policy: doc.policy, take: false }, moved), doc.id);
      } else if (refreshing) {
        dispatch(doc.id, { type: "resync" });
      }
    },
    claimForHandoff(doc: Doc, handoff: Handoff) {
      const work = claim(doc.id, { type: "claim", key: doc.key, policy: doc.policy, take: false }, undefined, handoff);
      track(work, doc.id);
      return work;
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
    /** The daemon already moved the file. Leave unresolved drafts where the user can recover them. */
    async moveOffline(from: DocKey, to: DocKey) {
      const conflicts = await writer.move(from, to).catch(() => undefined);
      if (!conflicts) {
        // Even listing the draft keys may have failed. Read them when the user asks to recover.
        deps.moveIssue?.({
          status: "failed",
          read: async () => {
            const keys = (await journal.list()).flatMap(({ key, entry }) =>
              entry.kind === "draft" && movedKey(key, from, to) ? [key] : [],
            );
            return remember(keys);
          },
        });
      } else if (conflicts.length) {
        const kept = conflicts.flatMap(({ key, entry }) => (entry.kind === "draft" ? [key] : []));
        deps.moveIssue?.({ status: "conflict", kept: remember(kept) });
      }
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

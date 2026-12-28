import { create } from "zustand";
import type { RpcClient } from "../../rpc/client";
import type { DocKey, DocPolicy, TextEdit } from "../../rpc/gen/rpc";
import { type DocumentEditor, updateDocument } from "./diskReload";
import { deletedEdit, pendingJournal } from "./drafts";
import {
  browserTimers,
  createEffectRunner,
  type EffectDeps,
  type EffectRunner,
  movedKey,
  type NoteHandoffProgress,
  type SavedDocument,
  type Timers,
} from "./effects";
import { type CloseChoice, closedDoc, type Doc, type DocEvent, type Draft, sameRev } from "./machine";
import { indexedDbJournal, keyId, type OfflineJournal } from "./offlineJournal";
import { windowId } from "./windowId";

export type DocumentsClient = Pick<RpcClient, "state" | "call" | "subscribe" | "onState">;
export interface DocumentsDeps extends Pick<EffectDeps, "moveIssue"> {
  journal?: OfflineJournal;
  windowId?: string;
  timers?: Timers;
  /** Lease renewal period; the daemon expires a lease after 60 s without use. */
  renewMs?: number;
}
export type ClosePrompt = (docs: Doc[], signal: AbortSignal) => Promise<Record<string, CloseChoice> | undefined>;
export const needsCloseChoice = (doc: Doc) =>
  doc.editSeq > doc.savedSeq || doc.state === "Recovering" || doc.state === "Conflict" || doc.state === "Orphaned";

const sameDraft = (a?: Draft, b?: Draft) =>
  a === b ||
  (!!a &&
    !!b &&
    a.origin === b.origin &&
    a.local === b.local &&
    a.seq === b.seq &&
    a.text === b.text &&
    sameRev(a.baseRev, b.baseRev));

// A journal tick may update durability without changing the edit the user chose.
const sameEdit = (before: Doc, after: Doc) =>
  before.id === after.id &&
  keyId(before.key) === keyId(after.key) &&
  before.policy.kind === after.policy.kind &&
  before.leaseId === after.leaseId &&
  before.journalOrigin === after.journalOrigin &&
  before.editSeq === after.editSeq &&
  before.text === after.text &&
  before.mergeDraft === after.mergeDraft &&
  sameDraft(before.recovery, after.recovery) &&
  sameDraft(before.recovery?.other, after.recovery?.other);

const sameTarget = (before: Doc, after?: Doc) =>
  !!after &&
  sameEdit(before, after) &&
  before.state === after.state &&
  sameRev(before.diskRev, after.diskRev) &&
  sameRev(before.deletedRev, after.deletedRev) &&
  sameRev(before.conflictRev, after.conflictRev);

// An older in-flight save can finish while close waits. It must cover only the
// submitted edit and leave the approved buffer and lease unchanged.
const settledTarget = (before: Doc, after: Doc) =>
  sameTarget(before, after) ||
  (before.state === "Saving" &&
    before.inflight?.seq === after.savedSeq &&
    (after.state === "Dirty" || after.state === "Clean") &&
    sameEdit(before, after));

const canAcceptNote = (doc: Doc) =>
  doc.policy.kind === "note" &&
  doc.state === "ReadOnly" &&
  doc.readOnly?.reason === "leased_elsewhere" &&
  !doc.leaseId &&
  !doc.diskReadOnly &&
  !doc.deletedRev &&
  doc.editSeq <= doc.savedSeq &&
  !doc.recovery &&
  !doc.mergeDraft &&
  doc.conflictRev === undefined &&
  !doc.closing &&
  !doc.closeRequested;

// A failed transfer keeps the same editor locked until a new claim settles its ownership.
type CloseLock = true | "reclaiming" | "claimFailed";

export interface DocumentsStore {
  docs: Record<string, Doc>;
  windowClosing: boolean;
  closingDocs: Record<string, CloseLock>;
  /** During handoff, keep the editor locked and recoverable until the destination accepts it. */
  closeSafely(
    key: DocKey,
    choice?: CloseChoice,
    shown?: Doc,
    handoff?: (
      active: () => boolean,
      returned: (expires: number) => Promise<void>,
      first: Promise<boolean>,
    ) => Promise<boolean>,
    canCloseAfterHandoff?: () => boolean,
  ): Promise<boolean>;
  /** Only the visible note in a reused window can accept a transfer, without taking a lease. */
  acceptNoteHandoff(
    key: DocKey,
    visible: () => boolean,
    expires?: number,
    progress?: NoteHandoffProgress,
  ): Promise<boolean>;
  abortWindowClose(owner?: symbol): void;
  /** Freeze edits and await actual saves, including older in-flight writes. False keeps buffers visible. */
  prepareWindowClose(choose?: ClosePrompt, owner?: symbol): Promise<boolean>;
  cancelWindowClose(owner?: symbol): void;
  /** Binds the store to one daemon session. Returns the disconnect function, which forgets every document. */
  connect(client: DocumentsClient, deps?: DocumentsDeps): () => void;
  open(key: DocKey, policy: DocPolicy): string;
  find(key: DocKey): Doc | undefined;
  dispatch(id: string, event: DocEvent): void;
  edit(key: DocKey, text: string): void;
  /** An edit that did not come from the editor (a daemon rewrite): the buffer and the editor both change. */
  replace(key: DocKey, text: string, edits?: readonly TextEdit[]): void;
  save(key: DocKey): void;
  close(key: DocKey, choice?: CloseChoice): void;
  resolve(key: DocKey, choice: "mine" | "disk" | "merged", text?: string): void;
  restore(key: DocKey): void;
  discard(key: DocKey): void;
  take(key: DocKey): void;
  /** An editor that owns per-document `EditorState`s receives undoable text replacements here. */
  registerEditor(editor: DocumentEditor): () => void;
  /** Actual save ACK, carrying the exact submitted sequence and text. */
  subscribeSaved(listener: (ack: SavedDocument) => void): () => void;
  /** Resolves once no effect is running (tests and shutdown). */
  settled(): Promise<void>;
}
const findIn = (docs: Record<string, Doc>, key: DocKey) => {
  const id = keyId(key);
  return Object.values(docs).find((doc) => keyId(doc.key) === id);
};

export const useDocuments = create<DocumentsStore>((set, get) => {
  let runner: EffectRunner | undefined;
  let nextId = 1;
  // An app exit and an individual window destroy can overlap in the same renderer.
  let closeRequest:
    | { owner?: symbol; controller: AbortController; reopen: { key: DocKey; policy: DocPolicy }[] }
    | undefined;
  // Rolling back a window close must not revive a handoff from before it started.
  let closeRound = 0;
  const savedListeners = new Set<(ack: SavedDocument) => void>();
  const editors = new Set<DocumentEditor>();
  const releasing = new Map<string, { leaseId: string }>();

  const unlocked = (id: string) => {
    const { [id]: _closing, ...rest } = get().closingDocs;
    return rest;
  };
  const dispatch = (id: string, input: DocEvent) => {
    const doc = get().docs[id];
    const lock = get().closingDocs[id];
    if (
      !doc ||
      ((get().windowClosing || lock) && (input.type === "edit" || input.type === "mergeDraft" || input.type === "take"))
    )
      return;
    if (input.type === "save" && (lock === "reclaiming" || (lock === "claimFailed" && get().windowClosing))) return;
    // Ctrl+S can retry a failed claim, but it cannot write without a confirmed lease.
    const event: DocEvent = lock === "claimFailed" && input.type === "save" ? { type: "reconnected" } : input;
    // The displayed read-only base can match the notification while differing
    // from the incoming claim. Compare this refresh with the offered bytes.
    const receiving = event.type === "external" && doc.state === "ReadOnly" && runner?.receivingHandoff(id);
    const step = updateDocument(doc, receiving ? { type: "resync" } : event, editors, get);
    let closingDocs = get().closingDocs;
    if (lock === "reclaiming" || lock === "claimFailed") {
      // The runner already filters stale claims, including replies after moves and disconnects.
      if (event.type === "claimed" || step.doc.state === "ReadOnly") closingDocs = unlocked(id);
      else if (event.type === "claimFailed") closingDocs = { ...closingDocs, [id]: "claimFailed" };
      else if (event.type === "reconnected") closingDocs = { ...closingDocs, [id]: "reclaiming" };
    }
    if (step.doc.state === "Closed") {
      const { [id]: _closed, ...rest } = get().docs;
      set({ docs: rest, closingDocs: lock ? unlocked(id) : closingDocs });
      runner?.cancel(id);
    } else if (step.doc !== doc) set({ docs: { ...get().docs, [id]: step.doc }, closingDocs });
    runner?.run(id, step.effects);
  };
  const byKey = (key: DocKey, event: DocEvent) => {
    const doc = findIn(get().docs, key);
    if (doc) dispatch(doc.id, event);
  };
  const all = (event: DocEvent) => {
    for (const id of Object.keys(get().docs)) dispatch(id, event);
  };

  return {
    docs: {},
    windowClosing: false,
    closingDocs: {},
    abortWindowClose(owner) {
      if (closeRequest && closeRequest.owner === owner) closeRequest.controller.abort();
    },
    async acceptNoteHandoff(key, visible, expires = Infinity, progress) {
      const first = get().find(key);
      const own = runner;
      const connection = own?.connectionId;
      if (!own || !connection || !first || get().windowClosing || get().closingDocs[first.id]) return false;
      const { id } = first;
      const round = closeRound;
      const connected = () => runner === own && own.connectionId === connection;
      const current = () =>
        connected() && round === closeRound && !get().windowClosing && visible() && get().find(key)?.id === id;
      // A preceding lease loss or external read can still be in flight.
      await own.settled(id);
      const doc = get().docs[id];
      // Expiry bars a new claim. An already granted lease can still arrive after
      // the sender timed out and found this window holding it.
      if (Date.now() >= expires || !current() || !doc || get().closingDocs[id] || !canAcceptNote(doc)) return false;
      set({ closingDocs: { ...get().closingDocs, [id]: true } });
      try {
        await own.claimForHandoff(doc, {
          expires,
          progress,
          current: () => {
            const latest = get().docs[id];
            return current() && latest?.key === doc.key && canAcceptNote(latest);
          },
          // On a close/reopen the replacement can own the same daemon lease.
          canRelease: (at) =>
            connected() &&
            !Object.values(get().docs).some((other) => other.id !== id && keyId(other.key) === keyId(at)),
        });
        const accepted = get().docs[id];
        return current() && accepted?.state === "Clean" && !!accepted.leaseId;
      } finally {
        if (runner === own && get().closingDocs[id] === true) set({ closingDocs: unlocked(id) });
      }
    },
    async closeSafely(key, choice, shown, handoff, canCloseAfterHandoff) {
      const initial = get().find(key);
      if (shown && !sameTarget(shown, initial)) return false;
      if (!initial) return true;
      if (get().closingDocs[initial.id]) return false;
      const own = runner;
      if (!own) return false;
      const id = initial.id;
      const connection = own.connectionId;
      const round = closeRound;
      const connected = () => runner === own && !!connection && own.connectionId === connection;
      const active = () => (handoff ? connected() && round === closeRound && !get().windowClosing : runner === own);
      if (!active()) return false;
      const settle = () => own.settled(handoff ? id : undefined);
      // Conflict comparison can also return Clean when the disk matches. A handoff
      // of an edited buffer requires the actual reply for this lease and edit.
      let acknowledged = initial.editSeq <= initial.savedSeq;
      const off =
        handoff && !acknowledged
          ? get().subscribeSaved((ack) => {
              if (
                ack.id === id &&
                ack.leaseId === initial.leaseId &&
                ack.seq === initial.editSeq &&
                ack.text === initial.text
              )
                acknowledged = true;
            })
          : undefined;
      let releaseRequest: { leaseId: string } | undefined;
      let released: string | undefined;
      let firstClaim: ((blocked: boolean) => void) | undefined;
      set({ closingDocs: { ...get().closingDocs, [id]: true } });
      // Handoff always saves. The save consumes its debounce, but a move before
      // that point must leave the original autosave and journal timers intact.
      if (!handoff) own.cancel(id);
      try {
        await settle();
        const doc = get().docs[id];
        if (!doc) return !choice && !get().find(key);
        if (!active() || keyId(doc.key) !== keyId(key)) return false;
        if ((choice || initial.state === "Orphaned" || doc.state === "Orphaned") && !settledTarget(initial, doc))
          return false;
        let confirmed = doc;
        if (needsCloseChoice(doc)) {
          if (!choice) return false;
          if (doc.mergeDraft && choice === "keep") return false;
          if (doc.state === "Recovering" && doc.editSeq > doc.savedSeq && choice !== "discardAll") return false;
          if (choice === "save") {
            if (doc.state !== "Dirty" && doc.state !== "Orphaned" && doc.state !== "Clean") return false;
            if (doc.state !== "Clean") dispatch(id, { type: "save" });
            await settle();
            const saved = get().docs[id];
            if (!saved || saved.state !== "Clean" || saved.editSeq > saved.savedSeq || !sameEdit(doc, saved))
              return false;
            confirmed = saved;
          } else {
            const durable = choice === "keep" ? await own.durable.keep(doc) : await own.durable.discard(doc);
            if (!durable) {
              const latest = get().docs[id];
              if (runner === own && choice === "keep" && latest) own.run(id, pendingJournal(latest));
              return false;
            }
          }
        }
        const current = get().docs[id];
        if (!current || !active() || !sameTarget(confirmed, current) || (handoff && !acknowledged)) return false;
        // Renewing an already released lease would reclaim it while the reply is pending.
        if (handoff && current.leaseId) {
          releaseRequest = { leaseId: current.leaseId };
          releasing.set(id, releaseRequest);
        }
        if (!(await own.durable.release(current))) {
          // Even a cancelled handoff may have released the lease before the reply was lost.
          // On disconnect, onState hands the lock to the reconnect claim instead.
          if (handoff && current.leaseId && connected() && !(await own.stillLeased(current.leaseId)))
            released = current.leaseId;
          return false;
        }
        const unchanged = () => active() && sameTarget(current, get().docs[id]);
        if (handoff) {
          released = current.leaseId;
          await settle();
          if (!unchanged()) return false;
          try {
            // The receiver can return its lease while our first claim is still in flight.
            const returned = async (expires: number) => {
              await settle();
              const sameSource = () => {
                const latest = get().docs[id];
                if (!active() || latest?.key !== current.key) return false;
                return latest.editSeq === current.editSeq && latest.journalOrigin === current.journalOrigin;
              };
              if (sameSource()) await get().acceptNoteHandoff(key, sameSource, expires);
            };
            const first = new Promise<boolean>((resolve) => {
              firstClaim = resolve;
            });
            if (!(await handoff(unchanged, returned, first))) return false;
          } finally {
            // A readable-again file or reconnect can start another claim during native creation.
            if (runner === own) await settle();
          }
          if (canCloseAfterHandoff && !canCloseAfterHandoff()) return false;
        }
        if (!unchanged()) return false;
        const { [id]: _closed, ...rest } = get().docs;
        set({ docs: rest });
        own.cancel(id);
        return true;
      } finally {
        off?.();
        // A reconnect can hand this document to a later close before native creation returns.
        const ownsClose = !releaseRequest || releasing.get(id) === releaseRequest;
        if (releaseRequest && ownsClose) releasing.delete(id);
        if (ownsClose && get().closingDocs[id] === true) {
          const retained = get().docs[id];
          if (released && retained?.leaseId === released && runner === own) {
            // Keep the editor locked across the new claim of its current key. Never take a peer's lease.
            set({ closingDocs: { ...get().closingDocs, [id]: "reclaiming" } });
            dispatch(id, { type: "leaseLost", reason: "expired", leaseId: released });
          } else if (released && retained && runner === own && !retained.leaseId && retained.state !== "ReadOnly") {
            set({ closingDocs: { ...get().closingDocs, [id]: "claimFailed" } });
          } else {
            if (handoff && retained && runner === own) own.run(id, pendingJournal(retained));
            set({ closingDocs: unlocked(id) });
          }
        }
        // Start the fallback clock only after this document's ordinary claim returned.
        if (firstClaim) void settle().then(() => firstClaim?.(active() && get().docs[id]?.state === "ReadOnly"));
      }
    },
    cancelWindowClose(owner) {
      if (!closeRequest || closeRequest.owner !== owner) return;
      const { reopen } = closeRequest;
      closeRequest = undefined;
      set({ windowClosing: false });
      for (const doc of reopen) get().open(doc.key, doc.policy);
    },
    async prepareWindowClose(choose, owner) {
      if (get().windowClosing) return false;
      closeRound++;
      const request = new AbortController();
      const closedForWindow: { key: DocKey; policy: DocPolicy }[] = [];
      closeRequest = { owner, controller: request, reopen: closedForWindow };
      const own = runner;
      set({ windowClosing: true });
      const fail = () => {
        if (closeRequest?.controller === request) get().cancelWindowClose(owner);
        return false;
      };
      // settle does not flush debounce timers. Drain older writes first, then explicitly
      // save the latest buffer; never use journalSeq (scheduled, not durable) as an ACK.
      await own?.settled();
      if (runner !== own || request.signal.aborted) return fail();
      const opened = Object.values(get().docs);
      const code = opened.filter((doc) => doc.policy.kind === "code");
      const deleted = opened.filter(deletedEdit);
      // A single button applies to every listed file. Ask separately before recreating
      // notes, and collect both decisions before touching any draft.
      const choices: Record<string, CloseChoice> = {};
      for (const group of [code.filter(needsCloseChoice), deleted]) {
        if (!group.length) continue;
        const answer = await choose?.(group, request.signal).catch(() => undefined);
        if (!answer || request.signal.aborted || runner !== own) return fail();
        for (const doc of group) {
          const choice = answer[doc.id];
          if (!choice) return fail();
          choices[doc.id] = choice;
        }
      }
      for (const doc of [...code, ...deleted]) {
        if (request.signal.aborted || runner !== own || !sameTarget(doc, get().docs[doc.id])) return fail();
        if (!(await get().closeSafely(doc.key, choices[doc.id], doc))) return fail();
        closedForWindow.push({ key: doc.key, policy: doc.policy });
      }
      if (request.signal.aborted) return fail();
      for (const doc of Object.values(get().docs)) {
        if (doc.policy.kind === "note" && doc.state === "Dirty") dispatch(doc.id, { type: "save" });
      }
      await own?.settled();
      if (runner !== own || request.signal.aborted) return fail();
      const safe = Object.values(get().docs).every(
        (doc) =>
          (doc.state === "Clean" || doc.state === "ReadOnly" || doc.state === "Orphaned") &&
          doc.editSeq <= doc.savedSeq,
      );
      if (!safe) return fail();
      own?.cancelAll();
      closedForWindow.push(...Object.values(get().docs).map(({ key, policy }) => ({ key, policy })));
      for (const doc of Object.values(get().docs)) dispatch(doc.id, { type: "close" });
      await own?.settled();
      if (runner !== own || request.signal.aborted || Object.keys(get().docs).length) return fail();
      // Remain frozen until the native window is destroyed (or destroy explicitly fails).
      return true;
    },
    connect(client, deps = {}) {
      closeRequest?.controller.abort();
      const journal = deps.journal ?? indexedDbJournal();
      const own = createEffectRunner({
        client,
        journal,
        moveIssue: deps.moveIssue,
        windowId: deps.windowId ?? windowId(),
        timers: deps.timers ?? browserTimers,
        dispatch: (id, event) => {
          if (runner === own) dispatch(id, event);
        },
        acceptsOffline: (id) => {
          const doc = get().docs[id];
          return doc && (doc.state === "Loading" || !!doc.awaitingJournal);
        },
        saved: (ack) => {
          if (runner !== own) return;
          for (const listener of savedListeners) {
            try {
              listener(ack);
            } catch {
              /* Isolate observers without logging document text. */
            }
          }
        },
        applyText: (id, text) => {
          for (const editor of editors) editor.apply(id, text);
        },
      });
      runner = own;
      const offs = [
        client.subscribe(
          "documents.changed",
          (_rev, p) => byKey(p.key, { type: "external", rev: p.rev }),
          () => all({ type: "resync" }),
        ),
        // A folder rename is announced once with the folder key: every open document below it moves.
        client.subscribe(
          "documents.moved",
          (_rev, p) => {
            const moved = own.moveOffline(p.from, p.to);
            const affected = Object.values(get().docs).flatMap((doc) => {
              const to = movedKey(doc.key, p.from, p.to);
              return to ? [{ doc, to }] : [];
            });
            own.track(
              moved,
              affected.map(({ doc }) => doc.id),
            );
            for (const { doc, to } of affected) {
              dispatch(doc.id, { type: "moved", to });
              own.moveClaim(doc, to, moved);
            }
          },
          () => {},
        ),
        // The topic carries no reason: reclaim with `claim`, which answers read-only when another window took it.
        client.subscribe(
          "documents.lease_lost",
          (_rev, p) => {
            const pending = get().find(p.key);
            if (pending) own.leaseLost(pending.id, p.leaseId);
            const doc = Object.values(get().docs).find((d) => d.leaseId === p.leaseId);
            if (doc) dispatch(doc.id, { type: "leaseLost", reason: "expired", leaseId: p.leaseId });
          },
          () => {},
        ),
      ];
      let ready = client.state === "ready";
      // Documents opened before the session existed claim now.
      const early = Object.keys(get().docs);
      if (ready)
        own.track(
          own.flushTombstones().then(() => {
            for (const id of early) dispatch(id, { type: "reconnected" });
          }),
        );
      offs.push(
        client.onState((state) => {
          if (state !== "ready") {
            own.cancelClaims();
            // The daemon may have released the lease before the transport dropped the reply.
            // Only these transfers stay locked offline. The next claim unlocks or offers retry.
            if (runner === own && releasing.size) {
              const { docs, closingDocs } = get();
              const next = { ...closingDocs };
              for (const id of releasing.keys()) {
                if (!docs[id] || docs[id].state === "ReadOnly" || next[id] !== true) continue;
                next[id] = "reclaiming";
                releasing.delete(id);
              }
              set({ closingDocs: next });
            }
            ready = false;
            return;
          }
          if (ready) return;
          ready = true;
          // Pending daemon drops go first so a dropped draft is never saved again (AR-F13).
          own.track(own.flushTombstones().then(() => all({ type: "reconnected" })));
        }),
      );
      const renew = setInterval(() => {
        const { docs, closingDocs } = get();
        own.renew(
          Object.values(docs).flatMap(({ id, leaseId }) =>
            leaseId && releasing.get(id)?.leaseId !== leaseId && closingDocs[id] !== "reclaiming"
              ? [{ id, leaseId }]
              : [],
          ),
        );
      }, deps.renewMs ?? 20_000);
      return () => {
        for (const off of offs) off();
        clearInterval(renew);
        own.cancelAll();
        if (runner === own) {
          runner = undefined;
          closeRequest?.controller.abort();
          closeRequest = undefined;
          set({ docs: {}, windowClosing: false, closingDocs: {} });
        }
      };
    },
    open(key, policy) {
      const existing = findIn(get().docs, key);
      if (existing) return existing.id;
      const id = `doc-${nextId++}`;
      set({ docs: { ...get().docs, [id]: closedDoc(id, key, policy) } });
      dispatch(id, { type: "open", key, policy });
      return id;
    },
    find: (key) => findIn(get().docs, key),
    dispatch,
    edit: (key, text) => byKey(key, { type: "edit", text }),
    replace(key, text, edits) {
      const doc = findIn(get().docs, key);
      if (!doc) return;
      dispatch(doc.id, { type: "edit", text, rewrite: true });
      if (get().docs[doc.id]?.text !== text) return;
      for (const editor of editors) editor.apply(doc.id, text, edits);
    },
    save: (key) => byKey(key, { type: "save" }),
    close: (key, choice) => byKey(key, { type: "close", choice }),
    resolve: (key, choice, text) => byKey(key, { type: "resolve", choice, text }),
    restore: (key) => byKey(key, { type: "restore" }),
    discard: (key) => byKey(key, { type: "discard" }),
    take: (key) => byKey(key, { type: "take" }),
    registerEditor(editor) {
      editors.add(editor);
      return () => {
        editors.delete(editor);
      };
    },
    subscribeSaved(listener) {
      savedListeners.add(listener);
      return () => {
        savedListeners.delete(listener);
      };
    },
    settled: async () => {
      await runner?.settled();
    },
  };
});

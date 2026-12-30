import type { ErrorCode } from "../../rpc/client";
import type { Claimed, DiskRev, DocKey, DocPolicy, Eol, Expect, LeaseLoss, ReadOnly } from "../../rpc/gen/rpc";
import { type DocumentText, editedDocument, journalAcknowledged } from "./documentText";
import * as drafts from "./drafts";
import { type DropOrigins, entrySeq, type OfflineEntry, type Tombstone } from "./offlineJournal";

export type { Draft } from "./drafts";

export type DocState =
  | "Closed"
  | "Loading"
  | "Clean"
  | "Dirty"
  | "Saving"
  | "Recovering"
  | "Conflict"
  | "Orphaned"
  | "ReadOnly";

export interface Doc {
  id: string;
  key: DocKey;
  policy: DocPolicy;
  state: DocState;
  leaseId?: string;
  diskRev: DiskRev | null;
  editSeq: number;
  /** The user put text into this session. A rewrite by the daemon is not that. */
  typed?: boolean;
  savedSeq: number;
  journalSeq: number;
  /** Public write origin of the last lease, distinct from its private leaseId. */
  journalOrigin?: string;
  submitted?: { seq: number; origin?: string };
  awaitingJournal?: boolean;
  /** Last daemon journal observed or acknowledged, including across a reconnect. */
  serverJournal?: { seq: number; origin?: string };
  inflight?: { seq: number; baseRev: DiskRev | null; expect: Expect };
  /** A missing base after deletion still requires consent after a lease transfer or recovery. */
  deletedRev?: DiskRev;
  pendingExternal: (DiskRev | null)[];
  pendingReload?: { rev: DiskRev; text: string };
  conflictRev?: DiskRev | null;
  mergeDraft?: { text: string; rev: Doc["conflictRev"]; editSeq: number };
  disk?: { rev: DiskRev | null; text: string | null; readOnly?: ReadOnly };
  /** Disk content refusal is independent of another window holding the lease. */
  diskReadOnly?: ReadOnly;
  /** A draft to offer; `other` is a second, different draft (this device vs the daemon) offered too. */
  recovery?: drafts.Draft & { other?: drafts.Draft };
  text: string;
  eol: Eol;
  bom: boolean;
  readOnly?: ReadOnly;
  retry: boolean;
  error?: ErrorCode;
  closing: boolean;
  closeRequested: boolean;
}

export type DocEvent =
  | { type: "open"; key: DocKey; policy: DocPolicy }
  /** null means the device journal was empty. An omitted snapshot is unknown. */
  | { type: "claimed"; claimed: Claimed; offline?: OfflineEntry | null; retained?: true }
  | { type: "claimFailed"; code: ErrorCode }
  | { type: "edit"; text: DocumentText; rewrite?: boolean }
  | { type: "journalTick" }
  | { type: "journalSubmitted"; seq?: number }
  | { type: "journalOk"; seq: number; leaseId?: string }
  | { type: "journalFailed"; seq: number; code: ErrorCode; reason?: LeaseLoss; leaseId?: string }
  | { type: "journalLoaded"; leaseId?: string; origin?: string; seq: number; baseRev: DiskRev | null; text: string }
  | { type: "saveTick" }
  | { type: "save" }
  | { type: "saveOk"; rev: DiskRev; leaseId?: string }
  | { type: "saveFailed"; code: ErrorCode; rev?: DiskRev | null; reason?: LeaseLoss; leaseId?: string }
  | { type: "reconnected" }
  | { type: "resync" }
  | { type: "external"; rev: DiskRev | null }
  | { type: "diskLoaded"; rev: DiskRev | null; text: string | null; readOnly?: ReadOnly | null }
  | { type: "restore"; which?: "other" }
  | { type: "discard" }
  | { type: "mergeDraft"; draft?: Doc["mergeDraft"] }
  | { type: "resolve"; choice: "mine" | "disk" | "merged"; text?: string }
  | { type: "leaseLost"; reason: LeaseLoss; leaseId?: string }
  | { type: "take" }
  | { type: "moved"; to: DocKey }
  /** `discardAll` is the explicit "drop both drafts" choice of a Recovering document with unsaved edits. */
  | { type: "close"; choice?: CloseChoice };

export type Effect =
  | { type: "claim"; key: DocKey; policy: DocPolicy; take: boolean }
  | { type: "release"; leaseId: string }
  | { type: "save"; leaseId: string; seq: number; baseRev: DiskRev | null; expect: Expect; text: string }
  | { type: "journal"; leaseId: string; seq: number; baseRev: DiskRev | null; text: string }
  | { type: "journalRead"; leaseId: string }
  /** Drops both the daemon journal and this device's offline entry; there is no one-sided drop. */
  | ({ type: "journalDrop"; key: DocKey; uptoSeq: number; leaseId?: string } & DropOrigins)
  | { type: "replayDrop"; key: DocKey; leaseId: string; marker: Tombstone; entry: OfflineEntry }
  | { type: "offlineJournal"; key: DocKey; seq: number; baseRev: DiskRev | null; text: string }
  | { type: "scheduleJournal"; ms: 300 }
  | { type: "scheduleSave"; ms: 1000 }
  | { type: "readDisk"; key: DocKey; policy: DocPolicy }
  | { type: "applyText"; text: string; undoable: true };

export type CloseChoice = "save" | "discard" | "keep" | "discardAll";

export interface Step {
  doc: Doc;
  effects: Effect[];
}

export function closedDoc(id: string, key: DocKey, policy: DocPolicy): Doc {
  return {
    id,
    key,
    policy,
    state: "Closed",
    diskRev: null,
    editSeq: 0,
    savedSeq: 0,
    journalSeq: 0,
    pendingExternal: [],
    text: "",
    eol: "lf",
    bom: false,
    retry: false,
    closing: false,
    closeRequested: false,
  };
}

/** Errors after which the same save is retried once the connection (and lease) is back. */
const TRANSIENT: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "connection_lost",
  "internal",
  "cancelled",
  "daemon_restarting",
]);
/** States holding edits the disk does not have yet. */
const EDITING: ReadonlySet<DocState> = new Set<DocState>(["Dirty", "Saving", "Conflict", "Orphaned"]);

/** Content identity, the same rule as the daemon's CAS (`DiskRev::same_content`): a touch is not a change. */
export const sameRev = (a: DiskRev | null | undefined, b: DiskRev | null | undefined) =>
  a === b || (!!a && !!b && a.hash === b.hash && a.size === b.size);

const out = (doc: Doc, effects: Effect[] = []): Step => ({ doc, effects });
const claim = (d: Doc, take = false): Effect => ({ type: "claim", key: d.key, policy: d.policy, take });
const readDisk = (d: Doc): Effect => ({ type: "readDisk", key: d.key, policy: d.policy });
const apply = (text: string): Effect => ({ type: "applyText", text, undoable: true });
const fileRefusal = (reason?: ReadOnly | null) =>
  reason?.reason === "leased_elsewhere" ? undefined : (reason ?? undefined);
const unsaved = (d: Doc) => d.editSeq > d.savedSeq;
const autosave = (d: Doc): Effect[] => (d.policy.kind === "note" ? [{ type: "scheduleSave", ms: 1000 }] : []);
const release = (d: Doc): Effect[] => (d.leaseId ? [{ type: "release", leaseId: d.leaseId }] : []);
const closed = (d: Doc): Doc => ({ ...d, state: "Closed", leaseId: undefined, closing: false, closeRequested: false });

const staleLease = (d: Doc, leaseId?: string) => leaseId !== undefined && d.leaseId !== leaseId;

function startSave(d: Doc): Step {
  if (!d.leaseId) return out({ ...d, retry: true });
  const expect = d.diskRev ? "present" : "absent";
  const inflight = { seq: d.editSeq, baseRev: d.diskRev, expect } as const;
  const save = { type: "save", leaseId: d.leaseId, ...inflight, text: d.text } as const;
  return out({ ...d, state: "Saving", inflight, retry: false, error: undefined }, [save]);
}

// Both a new draft and an externally deleted file can have a null base. Only the former autosaves.
const draftState = (d: Doc) => (d.mergeDraft ? "Conflict" : d.deletedRev && !d.diskRev ? "Orphaned" : "Dirty");
// A foreign journal can postpone the comparison until the user chooses one draft.
const afterRecovery = (next: Doc): Effect[] => (next.state === "Dirty" ? autosave(next) : [readDisk(next)]);
const orphaned = (d: Doc) => out({ ...drafts.markDeleted(d), state: "Orphaned" });
const unedited = (d: Doc) => (d.diskReadOnly ? "ReadOnly" : d.deletedRev && !d.diskRev ? "Orphaned" : "Clean");

function loseLease(d: Doc, reason: LeaseLoss): Step {
  const base = { ...d, leaseId: undefined, inflight: undefined };
  if (reason === "taken")
    return out({ ...base, state: "ReadOnly", readOnly: d.diskReadOnly ?? { reason: "leased_elsewhere" } });
  if (d.state === "Closed" || d.state === "ReadOnly") return out(base);
  return out(
    { ...base, state: d.state === "Saving" ? draftState(d) : d.state, retry: d.retry || d.state === "Saving" },
    [claim(d)],
  );
}

function edit(d: Doc, text: DocumentText, rewrite?: boolean): Step {
  if (!EDITING.has(d.state) && d.state !== "Clean") return out(d);
  const disk = d.pendingReload;
  if (disk) d = { ...d, state: "Conflict", conflictRev: disk.rev, disk, pendingReload: undefined };
  const state = d.state === "Clean" ? "Dirty" : d.state;
  const typed = d.typed || !rewrite;
  const next = editedDocument(d, text, { state, typed, editSeq: drafts.nextSeq(d), closeRequested: false });
  return out(next, [{ type: "scheduleJournal", ms: 300 }, ...(state === "Dirty" ? autosave(d) : [])]);
}

/** Loading → Clean, Recovering or ReadOnly. Sequences continue above every journal already written. */
function loaded(d: Doc, c: Claimed, entry: OfflineEntry | undefined): Step {
  const format = { diskRev: c.rev, eol: c.eol, bom: c.bom, error: undefined, diskReadOnly: fileRefusal(c.readOnly) };
  if (c.readOnly || !c.leaseId)
    return out({
      ...d,
      ...format,
      state: "ReadOnly",
      leaseId: undefined,
      awaitingJournal: true,
      readOnly: c.readOnly ?? undefined,
      text: c.text ?? "",
    });
  const disk = c.text ?? "";
  const tomb = drafts.discardLimit(entry, c.journal);
  const server = c.journal && c.journal.seq > tomb ? drafts.serverDraft(c.journal) : undefined;
  const local = drafts.localDraft(entry);
  const deleted = drafts.missingBase(d, c.rev, local, server);
  const shown = deleted ? d.text : disk;
  const effects: Effect[] = (d.state === "ReadOnly" || d.leaseId) && shown !== d.text ? [apply(shown)] : [];
  const seen = Math.max(c.journal?.seq ?? 0, entry ? entrySeq(entry) : 0);
  const candidate = drafts.candidates(deleted ? null : disk, local, server);
  const base: Doc = {
    ...d,
    ...format,
    state: deleted ? "Orphaned" : "Clean",
    deletedRev: deleted,
    awaitingJournal: undefined,
    leaseId: c.leaseId,
    ...drafts.journalHistory(c),
    text: shown,
    editSeq: seen,
    savedSeq: seen,
    journalSeq: seen,
    readOnly: undefined,
  };
  if (candidate) {
    if (tomb) effects.push(drafts.drop(base, tomb));
    if (candidate.text === undefined || (candidate.other && candidate.other.text === undefined))
      effects.push({ type: "journalRead", leaseId: c.leaseId });
    return out({ ...base, state: "Recovering", recovery: candidate }, effects);
  }
  // Nothing worth recovering (same text, or a drop this device already chose): clear both journals.
  if (seen > 0) effects.push(drafts.drop(base, seen));
  return out(base, effects);
}

/** A different writer's draft must be offered before any retry, even if its sequence restarted. */
function foreignJournal(next: Doc, d: Doc, c: Claimed, local?: drafts.Draft): Step | undefined {
  const j = c.journal;
  if (!c.leaseId || (!d.recovery && (!j || drafts.knownJournal(d, j)))) return undefined;
  const mine = unsaved(d) || d.state === "Conflict";
  const shown = mine ? d.text : (c.text ?? "");
  const comparison = !mine && !c.rev && next.deletedRev ? null : shown;
  const recovery = drafts.candidates(comparison, local, j ? drafts.serverDraft(j) : undefined);
  if (!recovery) return undefined;
  const base: Doc = {
    ...next,
    state: "Recovering",
    recovery,
    retry: !!j?.deferred && next.retry,
    closeRequested: false,
    closing: false,
    inflight: undefined,
  };
  // A missing file still needs explicit recreation after either recovery choice.
  const doc = mine || (!c.rev && next.deletedRev) ? base : { ...base, diskRev: c.rev, text: shown };
  const effects: Effect[] = doc.text === d.text ? [] : [apply(doc.text)];
  if (j?.deferred) effects.push({ type: "journalRead", leaseId: c.leaseId });
  if (!mine) return out(doc, effects);
  // The daemon journal is theirs now: keep our buffer on this device until the user picks.
  const kept = drafts.offline(doc);
  return out(kept.doc, [...effects, ...kept.effects]);
}

/** A claim after reconnect, expiry or [take]: the buffer and its base rev stay. */
function reclaimed(d: Doc, { claimed: c, local, floor }: ReturnType<typeof drafts.reclaimJournal>): Step {
  if (c.readOnly || !c.leaseId) {
    // A missing file while another window holds the lease is still an external
    // deletion. Retain the last readable base until we can reclaim and compare.
    const keep = unsaved(d) || d.state === "Recovering" || d.state === "Orphaned" || (!c.rev && !!d.diskRev);
    const text = keep ? d.text : (c.text ?? d.text);
    const diskReadOnly = fileRefusal(c.readOnly);
    const next: Doc = {
      ...d,
      state: "ReadOnly",
      leaseId: undefined,
      readOnly: c.readOnly ?? undefined,
      diskReadOnly,
      text,
    };
    return out(keep || diskReadOnly ? next : { ...next, diskRev: c.rev }, text === d.text ? [] : [apply(text)]);
  }
  let next: Doc = {
    ...d,
    leaseId: c.leaseId,
    ...drafts.journalHistory(c),
    readOnly: undefined,
    diskReadOnly: undefined,
    error: undefined,
    ...drafts.above(d, floor),
  };
  const missing = drafts.missingBase(d, c.rev, local, c.journal);
  if (missing) next = drafts.markDeleted(next, missing);
  const offered = foreignJournal(next, d, c, local);
  if (offered) return offered;
  // The new claim is authoritative for daemon drafts. Local candidates were carried forward above.
  if (d.state === "ReadOnly" || d.state === "Recovering")
    next = { ...next, state: unsaved(d) ? draftState(next) : unedited(next), recovery: undefined };
  if (next.state === "Conflict" && next.mergeDraft) return diskLoaded(next, c.rev, c.text);
  if (next.state === "Orphaned" && c.rev) return diskLoaded({ ...next, retry: false }, c.rev, c.text);
  if (missing && (next.state === "Dirty" || next.state === "Clean")) return orphaned(next);
  if (next.state === "Clean" && c.rev && (d.state === "ReadOnly" || !sameRev(c.rev, d.diskRev))) {
    const text = c.text ?? "";
    return out({ ...next, diskRev: c.rev, text }, text === d.text ? [] : [apply(text)]);
  }
  if ((next.state === "Dirty" || next.state === "Orphaned") && next.retry) return startSave(next);
  return out(next);
}

function external(d: Doc, rev: DiskRev | null): Step {
  switch (d.state) {
    case "Saving":
      return out({ ...d, pendingExternal: [...d.pendingExternal, rev] });
    case "Clean":
    case "Dirty":
      if (!rev) return orphaned(d);
      if (sameRev(rev, d.diskRev)) return out(d);
      if (d.state === "Clean") return out(d, [readDisk(d)]);
      return out({ ...d, state: "Conflict", conflictRev: rev, disk: undefined }, [readDisk(d)]);
    case "Orphaned":
      if (!rev) return out(d);
      if (!unsaved(d)) return out(d, [readDisk(d)]);
      return out({ ...d, state: "Conflict", conflictRev: rev, disk: undefined }, [readDisk(d)]);
    case "Conflict":
      return out({ ...d, conflictRev: rev, disk: undefined }, [readDisk(d)]);
    case "Recovering":
      return sameRev(rev, d.diskRev) && !d.diskReadOnly ? out(d) : out(d, [readDisk(d)]);
    case "ReadOnly":
      return sameRev(rev, d.diskRev) && !d.diskReadOnly ? out(d) : out(d, [readDisk(d)]);
    default:
      return out(d);
  }
}

function diskLoaded(d: Doc, rev: DiskRev | null, text: string | null, readOnly?: ReadOnly | null): Step {
  const changed = !sameRev(rev, d.diskRev);
  const diskReadOnly = fileRefusal(readOnly);
  const disk = { rev, text, readOnly: diskReadOnly };
  const classified = { ...d, diskReadOnly };
  // A present file with no text is never an empty editable document. Keep the
  // last readable base/buffer until classification or a successful claim resolves it.
  if (rev && text === null && !diskReadOnly) return out(d);
  switch (d.state) {
    case "Clean":
      if (diskReadOnly) return out({ ...classified, state: "ReadOnly", readOnly: diskReadOnly, disk, retry: false });
      if (!changed) return out(d);
      if (!rev) return orphaned(classified);
      return out({ ...classified, diskRev: rev, text: text ?? "" }, text === d.text ? [] : [apply(text ?? "")]);
    case "Recovering":
      // A deletion during comparison keeps the last readable text and all pending choices.
      if (!rev && d.diskRev) return out(drafts.markDeleted(classified));
      if (diskReadOnly || unsaved(d)) return out({ ...classified, disk });
      if (!changed) return out({ ...classified, disk: undefined });
      return out(
        { ...classified, disk: undefined, diskRev: rev, text: text ?? "" },
        text === d.text ? [] : [apply(text ?? "")],
      );
    case "ReadOnly":
      if (diskReadOnly) return out({ ...classified, readOnly: diskReadOnly, disk, retry: false });
      // Readable again: claim proves the current lease/format before enabling edits.
      if (d.diskReadOnly) return out({ ...d, disk }, [claim(d)]);
      if (unsaved(d) || !changed || !rev) return out(d);
      return out({ ...classified, diskRev: rev, text: text ?? "" }, text === d.text ? [] : [apply(text ?? "")]);
    case "Dirty":
      if (!changed && !diskReadOnly) return out(d);
      if (!rev) return orphaned(classified);
      return out({ ...classified, state: "Conflict", conflictRev: rev, disk });
    case "Orphaned":
      if (!rev) return out(d);
      if (!unsaved(d)) return diskLoaded({ ...d, state: "Clean" }, rev, text, readOnly);
      return out({ ...classified, state: "Conflict", conflictRev: rev, disk });
    case "Conflict":
      if (!d.mergeDraft && !diskReadOnly && rev && text === d.text) {
        const done: Doc = { ...classified, state: "Clean", diskRev: rev, savedSeq: d.editSeq, retry: false };
        return out({ ...done, conflictRev: undefined, disk: undefined }, [drafts.drop(d, d.journalSeq)]);
      }
      return out({ ...classified, conflictRev: rev, disk });
    default:
      return out(d);
  }
}

function saveOk(d: Doc, rev: DiskRev, leaseId?: string): Step {
  if (d.state !== "Saving" || !d.inflight || staleLease(d, leaseId)) return out(d);
  const seq = d.inflight.seq;
  const done = d.editSeq === seq;
  // Our own write echoes back with the new rev; a touch of the old content is no change either.
  const foreign = d.pendingExternal.filter((r) => !sameRev(r, rev) && !sameRev(r, d.inflight?.baseRev));
  // Dropping a kept draft raises what the daemon counts as saved to its number.
  const covered = done ? Math.max(seq, d.submitted?.seq ?? 0) : seq;
  const next: Doc = {
    ...d,
    diskRev: rev,
    deletedRev: undefined,
    savedSeq: covered,
    inflight: undefined,
    pendingExternal: [],
    retry: false,
    error: undefined,
    state: done ? "Clean" : "Dirty",
  };
  if (done && d.closing) return out(closed(next), [drafts.drop(d, seq), ...release(d)]);
  const effects = done ? [drafts.drop(d, covered)] : autosave(d);
  return out(next, foreign.length ? [...effects, readDisk(d)] : effects);
}

function saveFailed(d: Doc, e: DocEvent & { type: "saveFailed" }): Step {
  if (d.state !== "Saving" || !d.inflight || staleLease(d, e.leaseId)) return out(d);
  const base: Doc = { ...d, state: draftState(d), inflight: undefined, pendingExternal: [], closing: false };
  // Classified by the generated error code only, never by message text (CV-F02).
  if (e.code === "documents.conflict")
    return out({ ...base, state: "Conflict", conflictRev: e.rev ?? null, disk: undefined }, [readDisk(d)]);
  if (e.code === "documents.lease_lost") return loseLease({ ...base, retry: true }, e.reason ?? "expired");
  if (TRANSIENT.has(e.code)) return drafts.offline({ ...base, retry: true, error: e.code }, d.inflight.baseRev);
  return out({ ...base, error: e.code });
}

function resolve(d: Doc, e: DocEvent & { type: "resolve" }): Step {
  const rev = d.conflictRev ?? null;
  if (e.choice === "mine")
    return startSave({ ...d, diskRev: rev, disk: undefined, diskReadOnly: undefined, conflictRev: undefined });
  if (e.choice === "merged") {
    const text = e.text ?? d.text;
    const next: Doc = {
      ...d,
      state: "Dirty",
      text,
      diskRev: rev,
      editSeq: drafts.nextSeq(d),
      typed: true,
      disk: undefined,
      diskReadOnly: undefined,
    };
    return out({ ...next, conflictRev: undefined }, [
      apply(text),
      { type: "scheduleJournal", ms: 300 },
      ...autosave(d),
    ]);
  }
  if (d.disk?.text == null || d.disk.readOnly) return out(d);
  const text = d.disk.text;
  const next: Doc = { ...d, state: "Clean", text, diskRev: d.disk.rev, savedSeq: d.editSeq, retry: false };
  // The rejected draft must not come back as a recovery candidate (AR-F13).
  return out({ ...next, disk: undefined, conflictRev: undefined }, [apply(text), drafts.drop(d, d.journalSeq)]);
}

function close(d: Doc, asked: CloseChoice | undefined): Step {
  if (d.state === "Closed") return out(d);
  // Recovering over another window's draft with our own unsaved buffer: two drafts are at stake,
  // so only the explicit "discard both" closes; everything else keeps the window open and asks.
  if (d.state === "Recovering" && unsaved(d)) {
    if (asked !== "discardAll") return out({ ...d, closeRequested: true });
    return out(closed(d), [drafts.drop(d, Math.max(d.journalSeq, d.editSeq)), ...release(d)]);
  }
  const choice = asked === "discardAll" ? "discard" : asked;
  const orphanedClean = d.state === "Orphaned" && !unsaved(d);
  const pending = (EDITING.has(d.state) && !orphanedClean) || (d.state === "ReadOnly" && unsaved(d));
  if (d.state === "Recovering" && choice === "discard")
    return out(closed(d), [drafts.drop(d, d.journalSeq), ...release(d)]);
  if (!pending) return out(closed(d), release(d));
  if (!choice) return out({ ...d, closeRequested: true });
  // Read-only: the journals belong to the window holding the lease, so this buffer can be neither
  // kept nor saved here. Only an explicit [discard] forgets it; otherwise the window stays open.
  if (d.state === "ReadOnly") return choice === "discard" ? out(closed(d)) : out({ ...d, closeRequested: true });
  // Without a lease (waiting to reclaim) the drop covers only what this window journaled.
  const upto = d.leaseId ? Math.max(d.journalSeq, d.editSeq) : d.journalSeq;
  if (choice === "discard") return out(closed(d), [drafts.drop(d, upto), ...release(d)]);
  if (choice === "keep") {
    const draft = d.editSeq > d.journalSeq ? drafts.offline(d).effects : [];
    return out(closed(d), [...draft, ...release(d)]);
  }
  if (d.state === "Saving") return out({ ...d, closing: true, closeRequested: false });
  if (d.state === "Dirty" || d.state === "Orphaned") {
    const step = startSave({ ...d, closing: true, closeRequested: false });
    return step.doc.state === "Saving" ? step : out(d);
  }
  return out(d);
}

/** The §8.4 document state machine. Pure: every side effect is returned for the effect runner. */
export function reduce(d: Doc, e: DocEvent): Step {
  switch (e.type) {
    case "open": {
      if (d.state !== "Closed") return out(d);
      const next = closedDoc(d.id, e.key, e.policy);
      return out({ ...next, state: "Loading" }, [claim(next)]);
    }
    case "claimed": {
      if (d.state === "Closed") return out(d);
      if ((d.awaitingJournal || e.retained) && e.claimed.leaseId && e.offline === undefined)
        return out(drafts.retryRead(d, e.claimed.leaseId));
      if (d.state === "Loading" || (d.awaitingJournal && e.claimed.leaseId))
        return loaded(d, e.claimed, e.offline ?? undefined);
      const journal = drafts.reclaimJournal(d, e);
      const step = reclaimed(d, journal);
      if (journal.replay) step.effects.unshift(journal.replay);
      step.effects.push(...drafts.pendingJournal(step.doc));
      return step;
    }
    case "claimFailed":
      return d.state === "Closed" ? out(d) : out({ ...d, error: e.code });
    case "edit":
      return edit(d, e.text, e.rewrite);
    case "journalTick":
      return EDITING.has(d.state) && drafts.needsJournal(d) ? drafts.journalTick(d) : out(d);
    case "journalSubmitted":
      return out(drafts.submitted(d, e.seq));
    case "journalOk":
      if (staleLease(d, e.leaseId) || e.seq < (d.serverJournal?.seq ?? 0)) return out(d);
      return out(journalAcknowledged(d, e.seq));
    case "journalFailed":
      if (staleLease(d, e.leaseId)) return out(d);
      if (e.code === "documents.lease_lost") return loseLease(d, e.reason ?? "expired");
      if (!EDITING.has(d.state) || (e.code === "documents.stale_journal" && e.seq <= d.savedSeq)) return out(d);
      if (e.code === "documents.stale_journal") {
        // Another lease wrote a higher seq: keep the edit on this device and reseed from a claim.
        const kept = drafts.offline(d);
        return out(kept.doc, [...kept.effects, claim(d)]);
      }
      return TRANSIENT.has(e.code) ? drafts.offline(d) : out(d);
    case "journalLoaded": {
      if (d.state !== "Recovering" || staleLease(d, e.leaseId)) return out(d);
      const loaded = drafts.fillDeferred(d, e);
      if (!loaded) return out(d);
      if (loaded.recovery) return out({ ...d, ...loaded, retry: false });
      if (!unsaved(d)) return reduce(d, { type: "discard" });
      const next: Doc = { ...d, state: draftState(d), recovery: undefined };
      return next.retry && next.state === "Dirty" ? startSave(next) : out(next, afterRecovery(next));
    }
    case "saveTick":
      return d.state === "Dirty" && d.policy.kind === "note" ? startSave(d) : out(d);
    case "save":
      return d.state === "Dirty" || d.state === "Orphaned" ? startSave(d) : out(d);
    case "saveOk":
      return saveOk(d, e.rev, e.leaseId);
    case "saveFailed":
      return saveFailed(d, e);
    case "reconnected":
      if (d.state === "Closed" || d.state === "ReadOnly") return out(d);
      if (d.state === "Saving") {
        const kept = drafts.offline(
          {
            ...d,
            state: draftState(d),
            leaseId: undefined,
            inflight: undefined,
            pendingExternal: [],
            closing: false,
            retry: true,
          },
          d.inflight?.baseRev,
        );
        return out(kept.doc, [...kept.effects, claim(d)]);
      }
      return out({ ...d, leaseId: undefined }, [claim(d)]);
    case "resync":
      return d.state === "Closed" || d.state === "Loading" || d.state === "Saving" ? out(d) : out(d, [readDisk(d)]);
    case "external":
      return external(d, e.rev);
    case "diskLoaded":
      return diskLoaded(d, e.rev, e.text, e.readOnly);
    case "restore": {
      const text = e.which === "other" ? d.recovery?.other?.text : d.recovery?.text;
      if (d.state !== "Recovering" || text === undefined) return out(d);
      const kept = { text, recovery: undefined, typed: true, editSeq: drafts.nextSeq(d) };
      const next: Doc = { ...d, state: draftState(d), ...kept };
      return out(next, [apply(text), { type: "scheduleJournal", ms: 300 }, ...afterRecovery(next)]);
    }
    case "discard":
      if (d.state !== "Recovering") return out(d);
      if (unsaved(d)) {
        // Kept our unsaved buffer over another window's draft: drop only theirs, journal ours above it.
        // Our offline copy (seq editSeq) stays until a save covers it.
        const theirs = d.recovery?.seq ?? d.journalSeq;
        const next: Doc = { ...d, state: draftState(d), recovery: undefined, retry: false, editSeq: drafts.nextSeq(d) };
        return out(next, [drafts.drop(d, theirs), { type: "scheduleJournal", ms: 300 }, ...afterRecovery(next)]);
      }
      return out({ ...d, state: unedited(d), readOnly: d.diskReadOnly, recovery: undefined }, [
        drafts.drop(d, d.journalSeq),
      ]);
    case "mergeDraft":
      return d.state === "Conflict" ? out({ ...d, mergeDraft: e.draft }) : out(d);
    case "resolve":
      return d.state === "Conflict" ? resolve({ ...d, mergeDraft: undefined }, e) : out(d);
    case "leaseLost":
      return staleLease(d, e.leaseId) ? out(d) : loseLease(d, e.reason);
    case "take":
      return d.state === "ReadOnly" && d.readOnly?.reason === "leased_elsewhere" && !d.diskReadOnly
        ? out(d, [claim(d, true)])
        : out(d);
    case "moved":
      return out(drafts.afterMove(d, e.to));
    case "close":
      return close(d, e.choice);
  }
}

import type { Claimed, DiskRev, JournalView } from "../../rpc/gen/rpc";
import type { Doc, DocEvent, Effect, Step } from "./machine";
import { type DropOrigins, type OfflineEntry, pendingDrop } from "./offlineJournal";

/** A journal draft; `text` is missing until a deferred daemon journal has been read. */
export interface Draft {
  origin?: string;
  local?: boolean;
  seq: number;
  baseRev: DiskRev | null;
  text?: string;
}

/** A window opened after deletion can learn the missing file's history only from a kept draft. */
export function missingBase(d: Doc, rev: DiskRev | null, local?: Draft, server?: Pick<Draft, "baseRev"> | null) {
  if (rev) return;
  return d.diskRev ?? d.deletedRev ?? local?.baseRev ?? server?.baseRev ?? undefined;
}

export const markDeleted = (d: Doc, deletedRev = d.diskRev ?? d.deletedRev): Doc => ({
  ...d,
  deletedRev,
  diskRev: null,
  retry: false,
  error: undefined,
});

// Preserve deletion evidence in later drafts. File saves still use the actual, missing disk revision.
export const journalBase = (d: Doc, base = d.diskRev) => base ?? d.deletedRev ?? null;

/** The journal timer advances only for a scheduled write. A close attempt can fail before sending. */
export const submitted = (d: Doc, seq = d.editSeq): Doc => ({ ...d, submitted: { seq, origin: d.journalOrigin } });

/** Above every edit, save and kept draft: `savedSeq` can stand above `editSeq` after a kept draft. */
export const nextSeq = (d: Doc) => Math.max(d.editSeq, d.savedSeq, d.submitted?.seq ?? 0) + 1;
/** A note the user typed into, whose file is gone: no disk holds that text, saved before or not. */
export const deletedEdit = (d: Doc) =>
  d.policy.kind === "note" && d.state === "Orphaned" && (d.editSeq > d.savedSeq || !!d.typed);

export function offline(d: Doc, baseRev: DiskRev | null = d.diskRev): Step {
  return {
    doc: { ...d, journalSeq: Math.max(d.journalSeq, d.editSeq) },
    effects: [{ type: "offlineJournal", key: d.key, seq: d.editSeq, baseRev: journalBase(d, baseRev), text: d.text }],
  };
}

export const needsJournal = (d: Doc) => d.editSeq > Math.max(d.savedSeq, d.journalSeq);

/** A failed keep cancels the old debounce. Resume only the backup, including after a claim
 * discovers a deletion or a conflict. Neither transition grants permission to write the file. */
export function pendingJournal(d: Doc): Effect[] {
  if (!needsJournal(d) || (d.state !== "Dirty" && d.state !== "Conflict" && d.state !== "Orphaned")) return [];
  return [{ type: "scheduleJournal", ms: 300 }];
}

export function journalTick(d: Doc): Step {
  if (!d.leaseId) return offline(d);
  return {
    doc: { ...submitted(d), journalSeq: d.editSeq },
    effects: [{ type: "journal", leaseId: d.leaseId, seq: d.editSeq, baseRev: journalBase(d), text: d.text }],
  };
}

/** The daemon refuses a drop while another window holds the lease, so it carries ours when we have one. */
export const drop = (d: Doc, uptoSeq: number): Effect => ({
  type: "journalDrop",
  key: d.key,
  uptoSeq: Math.max(uptoSeq, d.submitted?.seq ?? 0),
  leaseId: d.leaseId,
  ...dropOrigins(d),
});
export const journalHistory = (c: Claimed) => ({
  journalOrigin: c.journalOrigin,
  submitted: undefined,
  serverJournal: c.journal ? { seq: c.journal.seq, origin: c.journal.origin } : undefined,
});

/**
 * Sequences continue above a journal another window (or an earlier lease) wrote, so the next
 * journal is never `stale_journal`. Unsaved edits stay unsaved.
 */
export function above(d: Doc, seq: number): Pick<Doc, "editSeq" | "savedSeq" | "journalSeq"> {
  const journalSeq = Math.max(d.journalSeq, seq);
  if (seq < d.editSeq) return { editSeq: d.editSeq, savedSeq: d.savedSeq, journalSeq };
  if (d.editSeq <= d.savedSeq) return { editSeq: seq, savedSeq: seq, journalSeq };
  return { editSeq: seq + 1, savedSeq: Math.max(d.savedSeq, seq), journalSeq };
}

/** Until a journal reply arrives either the observed draft or our submitted write may be on disk. */
export function dropOrigins(d: Doc): DropOrigins {
  const origin = d.serverJournal ? d.serverJournal.origin : d.journalOrigin;
  const pending = d.submitted?.origin;
  return { origin, pendingOrigin: pending !== origin ? pending : undefined };
}

export function discardLimit(entry: OfflineEntry | undefined, j: JournalView | null) {
  const pending = pendingDrop(entry);
  return pending && j?.origin && (pending.origin === j.origin || pending.pendingOrigin === j.origin)
    ? pending.dropUpto
    : 0;
}

/** A sequence orders writes by one lease only. An untagged journal has no proven writer. */
export function knownJournal(d: Doc, j: JournalView) {
  return (
    !!j.origin &&
    ((d.serverJournal?.origin === j.origin && d.serverJournal.seq === j.seq) ||
      (d.journalOrigin === j.origin && j.seq <= Math.max(d.journalSeq, d.submitted?.seq ?? 0)))
  );
}

export function localDraft(entry?: OfflineEntry): Draft | undefined {
  if (entry?.kind === "draft") return { seq: entry.seq, baseRev: entry.baseRev, text: entry.text, local: true };
}

export function serverDraft(j: JournalView): Draft {
  return { seq: j.seq, baseRev: j.baseRev, text: j.deferred ? undefined : (j.text ?? ""), origin: j.origin };
}

/** A deleted file has no text to compare (null). An intentionally empty draft still matters. */
export function candidates(shown: string | null, ...drafts: (Draft | undefined)[]): Doc["recovery"] {
  const [first, second] = drafts.filter((x): x is Draft => !!x && x.text !== shown).sort((a, b) => b.seq - a.seq);
  return first && (second && second.text !== first.text ? { ...first, other: second } : first);
}

export function pendingLocal(d: Doc): Draft | undefined {
  if (!d.recovery) return;
  const { other, ...first } = d.recovery;
  return first.local ? first : other?.local ? other : undefined;
}

// An undecided recovery belongs to its path. Once it moves, compare the new
// path's snapshots again before accepting a restore or discard. A live edit
// (including a merge in progress) still belongs to its editor.
export const reopenAfterMove = (d: Doc) =>
  !!d.recovery && d.editSeq <= d.savedSeq && !d.mergeDraft && (d.state === "Recovering" || d.state === "ReadOnly");

export function afterMove(d: Doc, key: Doc["key"]): Doc {
  if (d.state === "Closed") return d;
  if (!reopenAfterMove(d)) return { ...d, key };
  return { ...d, key, state: "Loading", awaitingJournal: true, recovery: undefined };
}

export function retryRead(d: Doc, leaseId: string): Doc {
  return { ...d, state: "Loading", readOnly: undefined, leaseId, awaitingJournal: true, error: "internal" };
}

/** A failed lookup cannot retire a recovery. Otherwise the same draft must still exist,
 * even if another renderer has since acknowledged its separate pending drop. */
function retainedLocal(d: Doc, entry?: OfflineEntry | null) {
  const candidate = pendingLocal(d);
  if (!candidate || entry === undefined) return candidate;
  if (entry?.kind !== "draft" || candidate.seq !== entry.seq || candidate.text !== entry.text) return;
  const a = candidate.baseRev;
  const b = entry.baseRev;
  if (a === b || (a && b && a.hash === b.hash && a.size === b.size && a.ino === b.ino && a.mtimeNs === b.mtimeNs))
    return candidate;
}

/** Replay only the named daemon draft, without adopting a shared local entry. */
export function reclaimJournal(d: Doc, { claimed, offline }: DocEvent & { type: "claimed" }) {
  const local = retainedLocal(d, offline);
  const { leaseId, journal } = claimed;
  const marker = pendingDrop(offline ?? undefined);
  const limit = discardLimit(offline ?? undefined, journal);
  if (leaseId && journal && offline && marker && limit > 0 && journal.seq <= limit) {
    const replay: Effect = { type: "replayDrop", key: d.key, leaseId, marker, entry: offline };
    return { claimed: { ...claimed, journal: null }, local, floor: marker.dropUpto, replay };
  }
  return { claimed, local, floor: journal?.seq ?? 0 };
}

/** Equal sequence numbers are possible for a local draft and a deferred server draft. */
export function fillDeferred(d: Doc, e: DocEvent & { type: "journalLoaded" }) {
  if (!d.recovery) return;
  const { other, ...first } = d.recovery;
  const pending = [first, other].find((x) => x && x.text === undefined && x.seq === e.seq && x.origin === e.origin);
  if (!pending) return;
  // After deletion the visible old text is no longer a copy on disk.
  const shown = d.deletedRev && !d.diskRev && d.editSeq <= d.savedSeq ? null : d.text;
  return { recovery: candidates(shown, pendingLocal(d), { ...pending, text: e.text }) };
}

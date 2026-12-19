import type { Claimed, DiskRev, JournalView } from "../../rpc/gen/rpc";
import type { Doc, DocEvent, Effect } from "./machine";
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

/** The daemon refuses a drop while another window holds the lease, so it carries ours when we have one. */
export const drop = (d: Doc, uptoSeq: number): Effect => ({
  type: "journalDrop",
  key: d.key,
  uptoSeq,
  leaseId: d.leaseId,
  ...dropOrigins(d),
});
export const journalHistory = (c: Claimed) => ({
  journalOrigin: c.journalOrigin,
  submittedOrigin: undefined,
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
  return { origin, pendingOrigin: d.submittedOrigin !== origin ? d.submittedOrigin : undefined };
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
      (d.journalOrigin === j.origin && j.seq <= d.journalSeq))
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

/** Equal sequence numbers are possible for a local draft and a deferred server draft. */
export function fillDeferred(d: Doc, e: DocEvent & { type: "journalLoaded" }) {
  if (!d.recovery) return;
  const { other, ...first } = d.recovery;
  const pending = [first, other].find((x) => x && x.text === undefined && x.seq === e.seq && x.origin === e.origin);
  if (!pending) return;
  // After deletion the visible old text is no longer a copy on disk.
  const shown = d.deletedRev && !d.diskRev && d.editSeq === d.savedSeq ? null : d.text;
  return { recovery: candidates(shown, pendingLocal(d), { ...pending, text: e.text }) };
}

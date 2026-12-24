import { dropOrigins, journalBase } from "./drafts";
import { journalWriter, sameEntry } from "./journalWriter";
import type { Doc } from "./machine";
import { entrySeq, type OfflineJournal } from "./offlineJournal";
import type { DocumentsClient } from "./store";

/** Closing needs an acknowledged durable write, unlike best-effort background journaling. */
export function durableClose(
  client: DocumentsClient,
  journal: OfflineJournal,
  writer = journalWriter(journal),
  submitted?: (doc: Doc, seq: number) => void,
) {
  return {
    async keep(doc: Doc): Promise<boolean> {
      // Once another window owns the lease, neither shared journal is ours to replace.
      if (doc.state === "Recovering" || doc.state === "ReadOnly") return false;
      // Deleted outside since the last save: the editor holds the only copy, and no draft is taken at a saved sequence.
      const saved = doc.state === "Orphaned" && doc.editSeq <= doc.savedSeq;
      // Nothing is left of a deleted file whose draft was discarded.
      if (saved && !doc.text) return true;
      // A drop may have raised what counts as saved to the number of an earlier kept draft.
      const seq = saved ? Math.max(doc.savedSeq, doc.submitted?.seq ?? 0) + 1 : doc.editSeq;
      const draft = { kind: "draft", seq, baseRev: journalBase(doc), text: doc.text } as const;
      if (client.state === "ready") {
        if (!doc.leaseId) return false;
        try {
          // Record the attempt even if the write lands but the reply never arrives.
          submitted?.(doc, seq);
          await client
            .call("documents.journal", {
              leaseId: doc.leaseId,
              seq: draft.seq,
              baseRev: draft.baseRev,
              text: draft.text,
            })
            .catch(() => {});
          const saved = await client.call("documents.journal_read", { leaseId: doc.leaseId });
          return (
            saved.seq === draft.seq &&
            saved.text === draft.text &&
            // External deletion clears diskRev but can leave this exact edit in
            // the journal with its original base. The lease and text still match.
            (doc.state === "Orphaned" || JSON.stringify(saved.baseRev) === JSON.stringify(draft.baseRev))
          );
        } catch {
          return false;
        }
      }
      try {
        // A later discard has to cover this number.
        submitted?.(doc, seq);
        if (!(await writer.put(doc.key, draft, (current) => !current || entrySeq(current) <= draft.seq))) return false;
        const saved = await journal.get(doc.key);
        return (
          saved?.kind === "draft" &&
          saved.seq === draft.seq &&
          saved.text === draft.text &&
          JSON.stringify(saved.baseRev) === JSON.stringify(draft.baseRev)
        );
      } catch {
        return false;
      }
    },
    async discard(doc: Doc): Promise<boolean> {
      const { editSeq, journalSeq, submitted: sent, recovery } = doc;
      // A draft kept for a deleted file may sit above the last edit.
      const uptoSeq = Math.max(editSeq, journalSeq, sent?.seq ?? 0, recovery?.seq ?? 0, recovery?.other?.seq ?? 0);
      try {
        // After a take, both shared journals belong to the new owner. Only forget this buffer.
        if (doc.state === "ReadOnly" && !doc.leaseId) return true;
        const tombstone = { kind: "tombstone", dropUpto: uptoSeq, ...dropOrigins(doc) } as const;
        if (!(await writer.put(doc.key, tombstone, (current) => !current || entrySeq(current) <= uptoSeq)))
          return false;
        if (!sameEntry(await journal.get(doc.key), tombstone)) return false;
        await client.call("documents.journal_drop", {
          key: doc.key,
          uptoSeq,
          ...dropOrigins(doc),
          ...(doc.leaseId ? { leaseId: doc.leaseId } : {}),
        });
        await writer.drop(doc.key, tombstone);
        return !(await journal.get(doc.key));
      } catch {
        return false;
      }
    },
    async release(doc: Doc): Promise<boolean> {
      if (!doc.leaseId || client.state !== "ready") return true; // Closed channels release their own leases.
      try {
        await client.call("documents.release", { leaseId: doc.leaseId });
        return true;
      } catch {
        return false;
      }
    },
  };
}

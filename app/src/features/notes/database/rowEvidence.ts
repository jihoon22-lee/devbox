import type { RpcClient } from "../../../rpc/client";
import type { Row } from "../../../rpc/gen/rpc";
import { useDocuments } from "../../documents/store";
import { noteKey } from "../notePaths";

// A document read may reject the gesture. Only the displayed row supplies its initial proof.
export async function fileRevision(client: RpcClient, path: string) {
  const key = noteKey(path);
  try {
    const disk = await client.call("documents.read", { key });
    if (disk.key.root === key.root && disk.key.path === path && disk.text !== null) return disk.rev?.hash;
  } catch {
    // A failed read cannot authorize a change.
  }
}

export interface RowEvidence {
  database: string;
  path: string;
  revision: string | null;
  assigned?: string;
}
export function beginRow(database: string, row: Row): RowEvidence | undefined {
  if (row.id !== null) return;
  return { database, path: row.path, revision: row.rev };
}
export const openRows = new Set<RowEvidence>();
export function watchRow(evidence: RowEvidence) {
  openRows.add(evidence);
  return () => {
    openRows.delete(evidence);
  };
}

// A successful save on the same lease records its submitted sequence and its new disk
// revision together. A reread, external update, failed save or lease transfer cannot do this.
export function followSaves(pending: () => Iterable<{ evidence?: RowEvidence }>) {
  useDocuments.subscribe((next, previous) => {
    if (next.docs === previous.docs) return;
    for (const id of Object.keys(previous.docs)) {
      const before = previous.docs[id]!;
      const sent = before.inflight;
      if (!sent?.baseRev || before.state !== "Saving" || before.key.root !== "vault" || !before.leaseId) continue;
      const after = next.docs[id];
      if (
        !after ||
        !after.diskRev ||
        after.inflight ||
        after.leaseId !== before.leaseId ||
        after.key.path !== before.key.path ||
        after.key.root !== before.key.root ||
        (after.state !== "Clean" && after.state !== "Dirty") ||
        after.savedSeq < sent.seq ||
        before.savedSeq >= sent.seq ||
        before.diskRev?.hash !== sent.baseRev.hash
      )
        continue;
      const advance = (item?: RowEvidence) => {
        if (item && !item.assigned && item.path === after.key.path && item.revision === sent.baseRev?.hash)
          item.revision = after.diskRev!.hash;
      };
      for (const item of openRows) advance(item);
      for (const item of pending()) advance(item.evidence);
    }
  });
}

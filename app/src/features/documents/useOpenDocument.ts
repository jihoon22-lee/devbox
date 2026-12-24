import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { create } from "zustand";
import type { DocKey, DocPolicy } from "../../rpc/gen/rpc";
import { usePane } from "../../workbench/pane";
import { keyId } from "./offlineJournal";
import { useDocuments } from "./store";
import { useInTransition } from "./transition";

/** Notes found with neither a file nor a draft. Outside the panes: asking for the note again clears it. */
const useMissing = create<{ ids: ReadonlySet<string> }>(() => ({ ids: new Set() }));

/** The user asked for the document again, or pressed [다시 확인]: the next look claims it. */
export function recheckDocument(key: DocKey): void {
  const id = keyId(key);
  if (useMissing.getState().ids.has(id))
    useMissing.setState(({ ids }) => ({ ids: new Set([...ids].filter((other) => other !== id)) }));
}

/**
 * Opens the document while it is on screen without a session. `missing`: a note with neither a file nor a
 * draft, whose lease is given back, since the first key typed into it would make the file again.
 */
export function useOpenDocument(key: DocKey, policy: DocPolicy): { missing: boolean; check(): void } {
  const id = keyId(key);
  const { id: pane } = usePane();
  const missing = useMissing((state) => state.ids.has(id));
  const busy = useInTransition(key);
  const closing = useDocuments((state) => state.windowClosing);
  // Single values, not the document: that is a new object with every key typed.
  const docId = useDocuments((state) => Object.values(state.docs).find((d) => keyId(d.key) === id)?.id);
  const open = !!docId;
  // The daemon leases a note that has no file with an empty text. A draft would be `Recovering` or `Orphaned`.
  const gone = useDocuments((state) => {
    const doc = Object.values(state.docs).find((d) => keyId(d.key) === id);
    return doc?.policy.kind === "note" && doc.state === "Clean" && !doc.diskRev && !doc.deletedRev;
  });
  const { kind } = policy;

  // Before the paint, so that the empty editor is never seen.
  useLayoutEffect(() => {
    if (!gone || busy || closing) return;
    useMissing.setState(({ ids }) => ({ ids: new Set(ids).add(id) }));
    const [root, path] = JSON.parse(id) as [string, string];
    useDocuments.getState().close({ root, path });
  }, [gone, busy, closing, id]);

  // A rename moves the session away before the popout that shows it has the new path: that is not a
  // document to open again.
  const held = useRef<{ key: string; doc: string }>(undefined);
  useEffect(() => {
    if (docId) held.current = { key: id, doc: docId };
  }, [docId, id]);

  useEffect(() => {
    if (open || missing || busy || closing) return;
    if (held.current?.key === id && useDocuments.getState().docs[held.current.doc]) return;
    const [root, path] = JSON.parse(id) as [string, string];
    useDocuments.getState().open({ root, path }, { kind });
  }, [open, missing, busy, closing, id, kind]);

  // A popout has no layout to ask again through: leaving the note forgets what was found.
  useEffect(() => {
    if (pane !== undefined) return;
    const [root, path] = JSON.parse(id) as [string, string];
    return () => recheckDocument({ root, path });
  }, [pane, id]);

  const check = useCallback(() => {
    const [root, path] = JSON.parse(id) as [string, string];
    recheckDocument({ root, path });
  }, [id]);
  // An open session is shown, whatever was once found under this name.
  return { missing: missing && !open, check };
}

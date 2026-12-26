import type { EditorView } from "@codemirror/view";
import type { RewriteRequest, TextEdit } from "../../rpc/gen/rpc";
import { quiet, whenQuiet } from "../documents/composition";
import { activeEditors } from "../documents/editorStates";
import type { Doc } from "../documents/machine";
import { keyId } from "../documents/offlineJournal";
import { needsQuiet } from "../documents/outsideText";
import { type DocumentsClient, useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";

/** The daemon waits 30 s; answer well before it gives up. */
const REPLY_WITHIN_MS = 20_000;
const DAEMON_REPLY_WAIT_MS = 30_000;

/** At the request deadline decline the rewrite. Only the input method can end a composition. */
function waitForComposition(view: EditorView): Promise<boolean> {
  return new Promise((resolve) => {
    const finish = (ready: boolean) => {
      clearTimeout(timer);
      resolve(ready);
    };
    const timer = setTimeout(() => {
      cancel();
      resolve(false);
    }, REPLY_WITHIN_MS);
    const cancel = whenQuiet(
      view,
      () => finish(true),
      () => finish(false),
    );
  });
}

/**
 * Applies UTF-16 `edits` (JS string offsets are UTF-16 already) from the end so earlier offsets
 * stay valid. Out-of-range or overlapping edits refuse the whole request.
 */
export function applyEdits(text: string, edits: TextEdit[]): string | null {
  const sorted = [...edits].sort((a, b) => b.fromUtf16 - a.fromUtf16 || b.toUtf16 - a.toUtf16);
  let limit = text.length;
  let out = text;
  for (const edit of sorted) {
    const { fromUtf16: from, toUtf16: to } = edit;
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < 0 || to < from || to > limit) return null;
    out = out.slice(0, from) + edit.text + out.slice(to);
    limit = from;
  }
  return out;
}

/** Resolves true once a save covering `seq` landed; false on conflict, lease loss, close or timeout. */
function savedThrough(id: string, seq: number, ms: number): Promise<boolean> {
  return new Promise((resolve) => {
    let off = () => {};
    const done = (ok: boolean) => {
      clearTimeout(timer);
      off();
      resolve(ok);
    };
    const check = (d: Doc | undefined) => {
      if (!d || d.state === "Conflict" || d.state === "ReadOnly" || d.state === "Recovering") done(false);
      else if (d.savedSeq >= seq && d.state !== "Saving") done(true);
    };
    const timer = setTimeout(() => done(false), ms);
    off = useDocuments.subscribe((s) => check(s.docs[id]));
    check(useDocuments.getState().docs[id]);
  });
}

export async function settleNote(path: string): Promise<void> {
  const store = useDocuments.getState();
  const doc = store.find(noteKey(path));
  if (!doc || store.windowClosing || store.closingDocs[doc.id] || (doc.state !== "Dirty" && doc.state !== "Saving"))
    return;
  if (doc.state === "Dirty") store.save(doc.key);
  await savedThrough(doc.id, doc.editSeq, 2000);
}

export function readAgain(path: string): void {
  const store = useDocuments.getState();
  const doc = store.find(noteKey(path));
  if (doc) store.dispatch(doc.id, { type: "resync" });
}

/** Match the note save's byte encoding before changing the holder's buffer. */
export function fitsNoteRewrite(doc: Pick<Doc, "policy" | "eol" | "bom">, text: string): boolean {
  if (doc.policy.kind !== "note" || text.includes("\0")) return false;
  const bytes = new TextEncoder();
  const disk = doc.eol === "crlf" ? text.replaceAll("\r\n", "\n").replaceAll("\n", "\r\n") : text;
  return (
    bytes.encode(disk).length + (doc.bom ? 3 : 0) <= 2 * 1024 * 1024 &&
    bytes.encode(JSON.stringify(text)).length - 2 <= 12 * 1024 * 1024
  );
}

/**
 * One `notes.rewrite_request` (rename links, append, daily summary): only the window holding the
 * lease answers, and only when its buffer is still the journaled one. The edits go into the buffer
 * and the editor as one undoable change, the note is saved, and the reply says whether it landed.
 */
export async function handleRewrite(client: DocumentsClient, request: RewriteRequest): Promise<void> {
  const store = useDocuments.getState();
  const doc = Object.values(store.docs).find(
    (d) => d.leaseId === request.leaseId && keyId(d.key) === keyId(request.key),
  );
  // Every window receives the topic; a reply from a non-holder would overwrite the holder's answer.
  if (!doc) return;
  const reply = (applied: boolean, declinedLeaseId?: string) =>
    client
      .call("notes.rewrite_reply", {
        opId: request.opId,
        key: request.key,
        applied,
        ...(declinedLeaseId && { declinedLeaseId }),
      })
      .then(
        () => {},
        () => {},
      );
  if (store.closingDocs[doc.id] || store.windowClosing) return reply(false, request.leaseId);
  const current = (doc.state === "Dirty" || doc.state === "Saving") && doc.editSeq === request.journalSeq;
  const next = current ? applyEdits(doc.text, request.edits) : null;
  if (next === null || !fitsNoteRewrite(doc, next)) return reply(false, request.leaseId);
  const view = activeEditors.get(doc.id);
  const deadline = Date.now() + REPLY_WITHIN_MS;
  if (view && needsQuiet(view, next, request.edits)) {
    const ready = await waitForComposition(view);
    const latest = useDocuments.getState();
    const fresh = latest.find(request.key);
    if (
      !ready ||
      Date.now() >= deadline ||
      activeEditors.get(doc.id) !== view ||
      !quiet(view) ||
      latest.windowClosing ||
      latest.closingDocs[doc.id] ||
      fresh?.id !== doc.id ||
      fresh.leaseId !== request.leaseId ||
      fresh.editSeq !== request.journalSeq ||
      (fresh.state !== "Dirty" && fresh.state !== "Saving")
    )
      return reply(false, request.leaseId);
  }
  store.replace(doc.key, next, request.edits);
  const seq = useDocuments.getState().docs[doc.id]?.editSeq ?? Number.POSITIVE_INFINITY;
  store.save(doc.key);
  return reply(await savedThrough(doc.id, seq, deadline - Date.now()));
}

/** Subscribes this window to rewrite requests; returns the unsubscribe function. */
export function listenRewrites(client: DocumentsClient): () => void {
  // A replay during save or after a lost reply would see the changed seq and
  // incorrectly claim that the buffer was never touched. Keep only identifiers
  // for the daemon's reply window, never the edits or their potentially secret text.
  const seen = new Map<string, number>();
  return client.subscribe(
    "notes.rewrite_request",
    (_rev, request) => {
      const now = performance.now();
      for (const [previous, expiry] of seen) {
        if (expiry > now) break;
        seen.delete(previous);
      }
      const id = JSON.stringify([request.opId, request.leaseId, keyId(request.key)]);
      if (seen.has(id)) return;
      seen.set(id, now + DAEMON_REPLY_WAIT_MS);
      void handleRewrite(client, request);
    },
    () => {},
  );
}

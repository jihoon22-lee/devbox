import { chooseDocumentClose } from "../features/documents/closePrompt";
import { movedKey } from "../features/documents/effects";
import type { CloseChoice, Doc } from "../features/documents/machine";
import { keyId } from "../features/documents/offlineJournal";
import { needsCloseChoice, useDocuments } from "../features/documents/store";
import { inTransition, runDocumentTransition, useTransitions } from "../features/documents/transition";
import { recheckDocument } from "../features/documents/useOpenDocument";
import { toDocKey } from "../features/source/editor/location";
import { forgetPosition, movePaths } from "../features/source/positions";
import { noteRecent } from "../features/source/store";
import type { RpcClient } from "../rpc/client";
import type { DocKey } from "../rpc/gen/rpc";
import { useToasts } from "../ui";
import { activePane, findPane, keepTab, type Layout, LIMITS, retarget, targetsIn } from "./layout";
import { CANCELLED, dropPanes, openTarget } from "./open";
import { changeLayout, useWorkbench } from "./store";
import { documentTarget, type Target, type TargetOf, targetKey } from "./target";

const layoutNow = () => useWorkbench.getState().layout;
const find = (key: DocKey) => useDocuments.getState().find(key);
const unsaved = (doc: Doc) => doc.editSeq > doc.savedSeq;
const warn = (title: string, body: string) => useToasts.getState().push({ tone: "warn", title, body });

/** How often the user asked for each document. A hand-over in flight reads it. */
const asked = new Map<string, number>();
export const askedFor = (key: DocKey) => asked.get(keyId(key)) ?? 0;
export function noteAsked(key: DocKey): void {
  asked.set(keyId(key), askedFor(key) + 1);
}
/** For tests: a run of the app in which nothing was asked for yet. */
export function resetAsked(): void {
  asked.clear();
}

/** Whether only the user can say what happens to the text. */
const mustAsk = (doc: Doc) =>
  doc.state === "Conflict" ||
  doc.state === "Recovering" ||
  (doc.state === "ReadOnly" && unsaved(doc)) ||
  (doc.policy.kind === "code" && (unsaved(doc) || doc.state === "Orphaned"));
const deletedEdit = (doc: Doc) => doc.policy.kind === "note" && doc.state === "Orphaned" && unsaved(doc);

/**
 * `closeSafely` stops the journal and autosave timers first. A document that stays open gets both back, so
 * that an edit is never left in memory alone.
 */
async function closeSafely(key: DocKey, choice?: CloseChoice, shown?: Doc): Promise<boolean> {
  const id = find(key)?.id;
  const done = await useDocuments.getState().closeSafely(key, choice, shown);
  // By ID: the document may have been renamed meanwhile.
  const { docs, closingDocs, dispatch } = useDocuments.getState();
  const left = done || !id || closingDocs[id] === true ? undefined : docs[id];
  if (left) {
    dispatch(left.id, { type: "journalTick" });
    // A save the daemon refused is not sent again by itself.
    // Nor is one sent that the user chose to discard.
    if (left.policy.kind === "note" && left.state === "Dirty" && !left.error && (choice ?? "save") === "save")
      dispatch(left.id, { type: "save" });
  }
  return done;
}

async function closeOne(key: DocKey, choice: CloseChoice | undefined, shown: Doc | undefined): Promise<boolean> {
  const doc = find(key);
  if (!doc) return true;
  if (choice) return closeSafely(key, choice, shown);
  // Nothing to lose, but `closeSafely` never closes a deleted document without a choice.
  if (doc.policy.kind === "note" && doc.state === "Orphaned" && !unsaved(doc)) {
    if (useDocuments.getState().closingDocs[doc.id]) return false;
    useDocuments.getState().close(key);
    return !find(key);
  }
  // A note whose save is still to come saves without asking, as when the window closes.
  return closeSafely(
    key,
    doc.policy.kind === "note" && unsaved(doc) && !mustAsk(doc) && !deletedEdit(doc) ? "save" : undefined,
  );
}

/**
 * Closes documents after the choice of saving and takes the panes of the closed ones out of the layout
 * itself, before their mark is lifted: a pane still there would claim its document again. Resolves to the
 * `targetKey`s of the closed ones, or `CANCELLED`.
 */
export async function closeDocuments(targets: TargetOf<"document">[]): Promise<Set<string>> {
  const closed = new Set<string>();
  if (useDocuments.getState().windowClosing) return closed;
  // One that is closing already is neither closed twice nor reported.
  const waiting = targets.filter((target) => {
    const doc = find(target);
    return !inTransition(target) && !(doc && useDocuments.getState().closingDocs[doc.id] === true);
  });
  const docs = waiting.flatMap((target) => find(target) ?? []);
  const chosen: Record<string, CloseChoice> = {};
  // Notes that a save would make again are asked about on their own, as when the window closes.
  for (const group of [docs.filter((doc) => mustAsk(doc) && !deletedEdit(doc)), docs.filter(deletedEdit)]) {
    if (!group.length) continue;
    const answer = await chooseDocumentClose(group, new AbortController().signal);
    if (!answer) return CANCELLED;
    Object.assign(chosen, answer);
  }
  let failed = false;
  for (const target of waiting) {
    if (inTransition(target)) continue;
    await runDocumentTransition(target, async () => {
      const shown = docs.find((doc) => keyId(doc.key) === keyId(target));
      const before = askedFor(target);
      if (!(await closeOne(target, shown && chosen[shown.id], shown))) {
        failed = true;
        return false;
      }
      // Pressed again while it closed: the pane stays and claims the document anew.
      if (askedFor(target) !== before) return false;
      closed.add(targetKey(target));
      dropPanes([targetKey(target)]);
      return true;
    });
  }
  if (failed) warn("닫지 못한 문서가 있습니다", "편집 내용과 복구본을 확인한 뒤 다시 닫으세요.");
  return closed;
}

let pending: (() => void) | undefined;

/**
 * At the tab limit a preview tab cannot be replaced first: a document that then fails to close would
 * have no tab to return to. `true` when the open waits for the old document to close.
 */
export function keptForReplace(target: Target, place: string, seen: boolean, again: () => void): boolean {
  // The last thing the user picked wins over one that still waits.
  if (seen) pending = undefined;
  if (place !== "preview") return false;
  const layout = layoutNow();
  if (layout.tabs.length < LIMITS.tabs || findPane(layout, targetKey(target))) return false;
  const tab = layout.tabs.find((tab) => tab.preview);
  const old = tab && targetsIn(tab.root)[0];
  if (old?.kind !== "document" || !find(old) || (!seen && tab!.id === layout.active)) return false;
  const running = waitingFor === keyId(old);
  if (!running && inTransition(old)) return false;
  pending = again;
  if (running) return true;
  waitingFor = keyId(old);
  void runDocumentTransition(old, async () => {
    const done = await closeSafely(old);
    const next = pending;
    pending = undefined;
    waitingFor = undefined;
    if (!done) warn("탭을 더 열 수 없습니다", "쓰지 않는 탭을 닫으세요.");
    else next?.();
    return done;
  });
  return true;
}
let waitingFor: string | undefined;

type DocumentPanes = Map<string, TargetOf<"document">>;
function documentsIn(layout: Layout): DocumentPanes {
  const panes: DocumentPanes = new Map();
  for (const tab of layout.tabs)
    for (const target of targetsIn(tab.root)) if (target.kind === "document") panes.set(targetKey(target), target);
  return panes;
}

/** A preview tab is replaced by the next press, so one with something to lose is a tab of its own. */
function keepEdited(): void {
  for (const doc of Object.values(useDocuments.getState().docs)) {
    if (!needsCloseChoice(doc)) continue;
    const tab = findPane(layoutNow(), targetKey(documentTarget(doc.key)))?.tab;
    if (tab?.preview) changeLayout((layout) => keepTab(layout, tab.id));
  }
}

/** A pane that just left took its document with it. What cannot close comes back as a tab behind. */
function closeLeft(target: TargetOf<"document">): void {
  const id = find(target)?.id;
  if (useDocuments.getState().windowClosing || findPane(layoutNow(), targetKey(target))) return;
  // With the pane goes where the file was read up to.
  if (!id) return forgetPosition(target);
  void runDocumentTransition(target, async () => {
    const done = await closeSafely(target);
    // Asked for again meanwhile, the new pane keeps the line that waits for it.
    if (done && !findPane(layoutNow(), targetKey(target))) forgetPosition(target);
    // By ID: renamed meanwhile, it comes back under its new name.
    const left = done ? undefined : useDocuments.getState().docs[id];
    const back = left && documentTarget(left.key);
    if (back && !findPane(layoutNow(), targetKey(back))) openTarget(back, { show: "behind" });
    return done;
  });
}

/**
 * Closes the documents whose pane just left the layout and moves the panes of renamed ones. A document that
 * never had a pane is not touched. Called once, by the main window's Shell.
 */
export function followDocuments(client: RpcClient): () => void {
  // Panes that left while their document was marked: looked at again when the mark is lifted.
  const later = new Map<string, { target: TargetOf<"document">; id?: string }>();
  const offs = [
    useWorkbench.subscribe(({ layout }, before) => {
      if (layout === before.layout) return;
      const now = documentsIn(layout);
      for (const [key, target] of documentsIn(before.layout)) {
        if (now.has(key)) continue;
        if (inTransition(target)) later.set(keyId(target), { target, id: find(target)?.id });
        else closeLeft(target);
      }
      keepEdited();
      // The recent files: each project file whose pane becomes the active one.
      const active = activePane(layout);
      const was = activePane(before.layout);
      if (active?.kind === "document" && active.root !== "vault" && (!was || targetKey(was) !== targetKey(active)))
        noteRecent(toDocKey(active));
    }),
    useTransitions.subscribe(({ busy }) => {
      for (const [mark, { target, id }] of later) {
        if (busy.has(mark)) continue;
        later.delete(mark);
        // By ID: renamed meanwhile, it is looked at under its new name.
        const doc = id ? useDocuments.getState().docs[id] : undefined;
        closeLeft(doc ? documentTarget(doc.key) : target);
      }
    }),
    // At once, before anything is drawn: a pane still under the old name would claim that name again.
    useDocuments.subscribe(({ docs }, before) => {
      if (docs === before.docs) return;
      for (const doc of Object.values(docs)) {
        const old = before.docs[doc.id];
        if (!old || keyId(old.key) === keyId(doc.key)) continue;
        const from = targetKey(documentTarget(old.key));
        recheckDocument(doc.key);
        // Before the pane leaves its old name, which would otherwise be taken for a closed one.
        movePaths(old.key, doc.key);
        changeLayout((layout) => retarget(layout, from, documentTarget(doc.key)));
      }
      keepEdited();
    }),
    // A pane without a session (restored behind). One with a session moves after its document did.
    client.subscribe(
      "documents.moved",
      (_rev, moved) => {
        movePaths(moved.from, moved.to);
        for (const [key, target] of documentsIn(layoutNow())) {
          const to = movedKey(target, moved.from, moved.to);
          if (!to || find(target)) continue;
          // The new name may have been looked for before, and not found then.
          recheckDocument(to);
          changeLayout((layout) => retarget(layout, key, documentTarget(to)));
        }
      },
      () => {},
    ),
  ];
  return () => {
    for (const off of offs) off();
  };
}

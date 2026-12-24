import { getAllWindows } from "@tauri-apps/api/window";
import { useToasts } from "../../ui";
import { askedFor } from "../../workbench/documents";
import { activePane, findPane } from "../../workbench/layout";
import { dropPanes } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { noteHandoffTimeout } from "../documents/effects";
import { useDocuments } from "../documents/store";
import { runDocumentTransition } from "../documents/transition";
import { openPopout } from "../terminal/popout";
import { requestNoteHandoff } from "./noteHandoff";
import { noteKey, noteTarget } from "./notePaths";

// A display check and the original handoff's recovery both need the same
// editor's close lock. A recovery waits for a display, but takes priority
// over new requests while settling its own reads.
const checking = new Map<string, Promise<unknown>>();
async function trackCheck<T>(id: string, operation: Promise<T>) {
  checking.set(id, operation);
  try {
    return await operation;
  } finally {
    if (checking.get(id) === operation) checking.delete(id);
  }
}

function warn(title: string) {
  useToasts.getState().push({ tone: "warn", title });
  return false;
}

/**
 * Whether the pane of the note may still close: not after the user left it and came back, asked for the
 * note again, or got it in a new pane meanwhile.
 */
function watchPane(path: string): { canClose(): boolean; stop(): void } {
  const key = targetKey(noteTarget(path));
  const paneOf = () => findPane(useWorkbench.getState().layout, key)?.id;
  const inIt = () => {
    const active = activePane(useWorkbench.getState().layout);
    return !!active && targetKey(active) === key;
  };
  const pane = paneOf();
  const asked = askedFor(noteKey(path));
  let was = inIt();
  let returned = false;
  const stop = useWorkbench.subscribe(() => {
    const is = inIt();
    if (is && !was) returned = true;
    was = is;
  });
  return {
    canClose: () => {
      const now = paneOf();
      return now === undefined || (now === pane && !returned && askedFor(noteKey(path)) === asked);
    },
    stop,
  };
}

/** The source's pane stays, locked, through save, release and native window creation; then it closes. */
export async function openNotePopout(path: string): Promise<void> {
  await runDocumentTransition(noteKey(path), async () => {
    const docs = useDocuments.getState();
    if (docs.windowClosing) return false;
    const key = noteKey(path);
    const doc = docs.find(key);
    if (doc?.state === "Conflict" || doc?.state === "Recovering" || doc?.recovery || doc?.mergeDraft)
      return warn("충돌이나 복구할 초안을 먼저 정리한 뒤 새 창으로 여세요");
    if (doc?.state === "Orphaned" || doc?.deletedRev)
      return warn("삭제된 노트입니다. Ctrl+S로 다시 만든 뒤 새 창으로 여세요");
    if (doc && (doc.state === "Loading" || (!doc.leaseId && doc.state !== "ReadOnly")))
      return warn("노트를 불러온 뒤 다시 시도해 주세요");
    if (doc?.state === "ReadOnly" && doc.editSeq > doc.savedSeq)
      return warn("편집권을 가져와 변경 내용을 저장한 뒤 새 창으로 여세요");

    const watched = watchPane(path);
    const { canClose } = watched;
    const transferring = !!doc?.leaseId && doc.state !== "ReadOnly";
    const needsEditor = doc?.state === "ReadOnly" && doc.readOnly?.reason === "leased_elsewhere";
    if (needsEditor && checking.has(doc.id)) return warn("편집권을 다시 확인하고 있습니다");
    // Native creation reports the same label for a new window and a reused one.
    // Snapshot existing windows in parallel with save/release. A new window claims on mount.
    const previous =
      "__TAURI_INTERNALS__" in window
        ? getAllWindows()
            .then((windows) => new Set(windows.map((w) => w.label)))
            .catch(() => null)
        : undefined;
    const open = async (
      active: () => boolean,
      returned?: (expires: number) => Promise<void>,
      first?: Promise<boolean>,
    ) => {
      const current = () => active() && canClose();
      const labels = previous && (await previous);
      if (labels === null || !current()) return false;
      const destination = await openPopout("note", path);
      if (!current()) return false;
      if (destination && (destination.browser || labels?.has(destination.label))) {
        if (!transferring) return requestNoteHandoff(destination, current, needsEditor ? "editor" : "display");
        if (!doc || !returned) return false;
        const recover = async (expires: number) => {
          const check = checking.get(doc.id);
          if (check) {
            await check.catch(() => false);
            expires = Date.now() + noteHandoffTimeout;
          }
          await trackCheck(doc.id, returned(expires));
        };
        return requestNoteHandoff(destination, current, recover, first);
      }
      return true;
    };
    try {
      // An unreadable external replacement can leave the last readable copy
      // read-only but still leased. A display check must not release that lease.
      const operation =
        doc && (transferring || !doc.leaseId)
          ? docs.closeSafely(key, "save", doc, open, canClose)
          : open(() => !useDocuments.getState().windowClosing && docs.find(key) === doc);
      const opened = await (needsEditor ? trackCheck(doc.id, operation) : operation);
      if (!opened && needsEditor) return warn("분리 창의 편집권을 확인하지 못해 원래 탭을 유지했습니다");
      if (!opened)
        return warn(
          transferring
            ? "저장 상태와 편집권을 확인한 뒤 다시 시도해 주세요"
            : "분리 창에서 이 노트가 열려 있는지 확인해 주세요",
        );
      // Before the mark is lifted: a pane left here would claim the note back.
      if (canClose() && !docs.find(key)) dropPanes([targetKey(noteTarget(path))]);
      return true;
    } catch {
      useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" });
      return false;
    } finally {
      watched.stop();
    }
  });
}

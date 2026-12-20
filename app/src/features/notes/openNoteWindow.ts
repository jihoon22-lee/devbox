import { getAllWindows } from "@tauri-apps/api/window";
import { useToasts } from "../../ui";
import { useDocuments } from "../documents/store";
import { openPopout } from "../terminal/popout";
import { requestNoteHandoff } from "./noteHandoff";
import { noteKey } from "./notePaths";
import { runNoteTransition } from "./noteTransition";
import { useNoteSelection } from "./selection";

function warn(title: string) {
  useToasts.getState().push({ tone: "warn", title });
  return false;
}

/** The source stays selected and locked through save, release and native window creation. */
export async function openNotePopout(path: string): Promise<void> {
  await runNoteTransition(path, async () => {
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

    const selection = useNoteSelection.getState();
    const reselected = () => useNoteSelection.getState() !== selection && useNoteSelection.getState().path === path;
    const transferring = !!doc?.leaseId && doc.state !== "ReadOnly";
    // Native creation reports the same label for a new window and a reused one.
    // Snapshot existing windows in parallel with save/release. A new window claims on mount.
    const previous =
      transferring && "__TAURI_INTERNALS__" in window
        ? getAllWindows()
            .then((windows) => new Set(windows.map((w) => w.label)))
            .catch(() => null)
        : undefined;
    const open = async (active: () => boolean = () => true, returned?: (expires: number) => Promise<void>) => {
      const current = () => active() && !reselected();
      const labels = previous && (await previous);
      if (labels === null || !current()) return false;
      const destination = await openPopout("note", path);
      if (!current()) return false;
      if (transferring && destination && (destination.browser || labels?.has(destination.label)))
        return requestNoteHandoff(destination, current, returned);
      return true;
    };
    try {
      const opened = doc ? await docs.closeSafely(key, "save", doc, open) : await open();
      if (!opened) return warn("저장 상태와 편집권을 확인한 뒤 다시 시도해 주세요");
      if (selection.path === path && useNoteSelection.getState() === selection && !docs.find(key))
        selection.select(undefined);
      return true;
    } catch {
      useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" });
      return false;
    }
  });
}

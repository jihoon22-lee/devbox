import { useEffect } from "react";
import { useRpcQuery } from "../../rpc/query";
import { folderSource, useStartSource } from "../../shell/startSource";
import { findPane, keepTab } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { type Target, targetKey } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NoteView } from "./NoteView";
import { noteMemory } from "./noteMemory";
import { noteKey, noteTarget } from "./notePaths";

/** A link followed from a note: the note that was read stays. */
function follow(from: string, target: Target, show?: "behind"): void {
  const tab = findPane(useWorkbench.getState().layout, targetKey(noteTarget(from)))?.tab;
  if (tab?.preview) changeLayout((layout) => keepTab(layout, tab.id));
  openTarget(target, { place: "preview", show });
}

/** A note that is on screen with its text goes to the head of the recent notes. */
function useRecent(path: string, vault: string | undefined): void {
  const arrived = useDocuments((state) => {
    const id = keyId(noteKey(path));
    const doc = Object.values(state.docs).find((other) => keyId(other.key) === id);
    // A note that is not there is leased with no file: it was not opened.
    return !!doc && doc.state !== "Loading" && doc.state !== "Closed" && !!doc.diskRev;
  });
  useEffect(() => {
    if (arrived && vault) noteMemory.opened(vault, path);
  }, [arrived, vault, path]);
}

export function NotePane({ path }: { path: string }) {
  const { active } = usePane();
  const vault = useRpcQuery("system.info", {}, { staleTime: Number.POSITIVE_INFINITY });
  useRecent(path, vault.data?.notesVaultReal);
  useStartSource("page", active ? folderSource(vault.data?.notesVault, path) : undefined);
  return (
    <NoteView
      path={path}
      onOpen={(to, show) => follow(path, noteTarget(to), show)}
      onOpenTarget={(target, show) => follow(path, target, show)}
      onClose={() => void closeTargets([targetKey(noteTarget(path))])}
    />
  );
}

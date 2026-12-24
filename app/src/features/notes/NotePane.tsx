import { useRpcQuery } from "../../rpc/query";
import { folderSource, useStartSource } from "../../shell/startSource";
import { findPane, keepTab } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { NoteView } from "./NoteView";
import { noteTarget } from "./notePaths";

/** A link followed from a note: the note that was read stays. */
function follow(from: string, to: string, show?: "behind"): void {
  const tab = findPane(useWorkbench.getState().layout, targetKey(noteTarget(from)))?.tab;
  if (tab?.preview) changeLayout((layout) => keepTab(layout, tab.id));
  openTarget(noteTarget(to), { place: "preview", show });
}

export function NotePane({ path }: { path: string }) {
  const { active } = usePane();
  const vault = useRpcQuery("system.info", {}, { staleTime: Number.POSITIVE_INFINITY });
  useStartSource("page", active ? folderSource(vault.data?.notesVault, path) : undefined);
  return (
    <NoteView
      path={path}
      onOpen={(to, show) => follow(path, to, show)}
      onClose={() => void closeTargets([targetKey(noteTarget(path))])}
    />
  );
}

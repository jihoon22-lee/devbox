import { noteAsked } from "../../workbench/documents";
import { activePane, closePane, openPane } from "../../workbench/layout";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { noteTarget } from "./notePaths";

/**
 * The note in the active pane, and choosing one as a press in the list does. For tests: by the layout
 * itself, so that a test which fakes a popout's address can still choose in its main window.
 */
export function noteSelection(): { path: string | undefined; select(path?: string): void } {
  const active = activePane(useWorkbench.getState().layout);
  return {
    path: active?.kind === "document" ? active.path : undefined,
    select(path) {
      if (!path) {
        if (active) changeLayout((layout) => closePane(layout, targetKey(active)));
        return;
      }
      changeLayout((layout) => openPane(layout, noteTarget(path), { place: "preview", show: true }));
      noteAsked(noteTarget(path));
    },
  };
}

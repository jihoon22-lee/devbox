import { popupOpen } from "../../../shell/keymap";
import { composing, startedHere } from "../../../workbench/input";
import { activePane } from "../../../workbench/layout";
import { isPaneVisible } from "../../../workbench/open";
import { useWorkbench } from "../../../workbench/store";
import { targetKey } from "../../../workbench/target";
import { shellTakes } from "../../terminal/shownPlaces";

/**
 * Taken at a press whose answer comes later. The result says whether the user is still where they pressed:
 * otherwise the answer must move neither the focus nor a shell.
 */
export function holdUser(paneKey: string | undefined): () => boolean {
  const typedNothing = startedHere();
  const takes = shellTakes();
  const from = document.activeElement;
  return () => {
    const at = document.activeElement;
    // The pressed button may be gone by now, which leaves the focus on the page or the pane's frame.
    const there = !at || at === document.body || at === from || at.getAttribute("data-pane-target") === paneKey;
    const active = activePane(useWorkbench.getState().layout);
    const front = !paneKey || (isPaneVisible(paneKey) && !!active && targetKey(active) === paneKey);
    return there && front && typedNothing() && takes === shellTakes() && !popupOpen() && !composing();
  };
}

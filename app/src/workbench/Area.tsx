import { useEffect, useId, useRef } from "react";
import { popupOpen } from "../shell/keymap";
import { usePageVisible } from "../shell/visibility";
import { DropOverlay } from "./DropOverlay";
import { cancelDrag } from "./drag";
import { FirstScreen } from "./FirstScreen";
import { composing } from "./input";
import { KINDS, type PaneKinds } from "./kinds";
import { useLabels } from "./labels";
import { activePane, targetsIn } from "./layout";
import { MovePaneDialog } from "./MovePaneDialog";
import { bodyDrawn, emptied, requestFocus } from "./open";
import { PaneCommands } from "./PaneCommands";
import { departed } from "./PaneFrame";
import { PaneTree } from "./PaneTree";
import { PaneContext } from "./pane";
import { useWorkbench } from "./store";
import { TabStrip } from "./TabStrip";
import { targetKey } from "./target";
import s from "./workbench.module.css";

/** `pageVisible` follows the host window only while someone listens. */
function WatchWindow() {
  usePageVisible();
  return null;
}

/** With no tab the first screen stands where the active pane would. */
const NO_TAB = { active: true, holdsFocus: () => true };
const nowhere = () => !document.activeElement || document.activeElement === document.body;

/** The body of the main window: a row of tabs, and the panes of the active one. */
export function Area({ kinds = KINDS }: { kinds?: PaneKinds }) {
  const layout = useWorkbench((state) => state.layout);
  const labels = useLabels(layout.tabs.flatMap((tab) => targetsIn(tab.root)));
  const tab = layout.tabs.find((tab) => tab.id === layout.active);
  const id = useId();
  const ids = { tab: (tabId: string) => `${id}tab-${tabId}`, panel: `${id}panel` };
  const panel = useRef<HTMLDivElement>(null);

  useEffect(bodyDrawn, []);
  useEffect(() => cancelDrag, []);
  // At the start nothing has the focus yet: the active pane takes it.
  useEffect(() => {
    const active = activePane(useWorkbench.getState().layout);
    if (active && nowhere() && !popupOpen()) requestFocus(targetKey(active));
  }, []);
  // A pane that went by itself hands the focus to the next frame only, never into its screen:
  // what the user types next must not land in another shell. With no tab left only a close of the
  // user's own gives it to the first button: a key typed ahead must not press it.
  useEffect(() => {
    if (!departed.focused) return;
    departed.focused = false;
    const next = layout.active ? ":scope > [data-active]" : emptied.byUser ? "button" : undefined;
    emptied.byUser = false;
    if (next && nowhere() && !popupOpen() && !composing())
      panel.current?.querySelector<HTMLElement>(next)?.focus({ preventScroll: true });
  }, [layout]);

  return (
    <div className={s.area} data-workbench="">
      <WatchWindow />
      <PaneCommands kinds={kinds} />
      <TabStrip tabs={layout.tabs} active={layout.active} kinds={kinds} labels={labels} ids={ids} />
      {/* Before the panel: its style asks for the overlay that stands ahead of it. */}
      <DropOverlay />
      {/* One parent for every tab: a pane merged into the shown tab stays the same element. */}
      <div
        ref={panel}
        className={s.panel}
        role={tab ? "tabpanel" : undefined}
        id={ids.panel}
        data-region="pane"
        aria-labelledby={tab && ids.tab(tab.id)}
      >
        {tab ? (
          <PaneTree tab={tab} kinds={kinds} labels={labels} />
        ) : (
          <PaneContext.Provider value={NO_TAB}>
            <FirstScreen />
          </PaneContext.Provider>
        )}
      </div>
      <MovePaneDialog tabs={layout.tabs} labels={labels} />
    </div>
  );
}

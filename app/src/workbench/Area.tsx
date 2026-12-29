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
import { type TabSet, TabStrip } from "./TabStrip";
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

/** The body of the main window. A switch alone changes neither the set of labels to read nor the move dialog. */
export function Area({ kinds = KINDS }: { kinds?: PaneKinds }) {
  const tabs = useWorkbench((state) => state.layout.tabs);
  const labels = useLabels(tabs.flatMap((tab) => targetsIn(tab.root)));
  const id = useId();
  const ids = { tab: (tabId: string) => `${id}tab-${tabId}`, panel: `${id}panel` };

  return (
    <div className={s.area} data-workbench="">
      <WatchWindow />
      <PaneCommands kinds={kinds} />
      <TabStrip tabs={tabs} kinds={kinds} labels={labels} ids={ids} />
      {/* Before the panel: its style asks for the overlay that stands ahead of it. */}
      <DropOverlay />
      <Panel tabs={tabs} kinds={kinds} labels={labels} ids={ids} />
      <MovePaneDialog tabs={tabs} labels={labels} />
    </div>
  );
}

/** One parent for every tab: a pane merged into the shown tab stays the same element. */
function Panel({ tabs, kinds, labels, ids }: TabSet) {
  const active = useWorkbench((state) => state.layout.active);
  const tab = tabs.find((tab) => tab.id === active);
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
    const next = tab ? ":scope > [data-active]" : emptied.byUser ? "button" : undefined;
    emptied.byUser = false;
    if (next && nowhere() && !popupOpen() && !composing())
      panel.current?.querySelector<HTMLElement>(next)?.focus({ preventScroll: true });
  }, [tab]);

  return (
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
  );
}

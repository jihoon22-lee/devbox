import type { RpcClient } from "../../../rpc/client";
import { pageVisible } from "../../../shell/visibility";
import { targetsIn } from "../../../workbench/layout";
import { useWorkbench } from "../../../workbench/store";
import { useAgentsUi } from "../ui";
import { resumeHeld } from "./feed";

/** Overlap the subscription with rendering the newly active tab. Only the
 * mounted pane can keep a reader after the activation task has finished. */
export function watchChatActivation(client: RpcClient) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const releases: (() => void)[] = [];
  function release() {
    clearTimeout(timer);
    for (const drop of releases.splice(0)) drop();
  }
  const off = useWorkbench.subscribe(({ layout }, previous) => {
    if (previous.layout.active === layout.active) return;
    release();
    if (!pageVisible() || client.state !== "ready") return;
    const active = layout.tabs.find((tab) => tab.id === layout.active);
    if (!active) return;
    const { detailTabs } = useAgentsUi.getState();
    for (const target of targetsIn(active.root)) {
      if (target.kind !== "agent" || (detailTabs[target.id] ?? "chat") !== "chat") continue;
      const drop = resumeHeld(client, target.id);
      if (drop) releases.push(drop);
    }
    if (releases.length) timer = setTimeout(release, 0);
  });
  return () => {
    off();
    release();
  };
}

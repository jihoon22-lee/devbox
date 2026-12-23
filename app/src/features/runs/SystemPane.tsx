import { openTarget } from "../../workbench/open";
import { useCurrentProject } from "../projects/store";
import { ObservationNavigation } from "./ObservationNavigation";
import s from "./RunsPage.module.css";
import { SystemOverview } from "./SystemOverview";
import { useSystemView } from "./systemView";

export function SystemPane() {
  const view = useSystemView((state) => state.view);
  // Ports and processes of the current project come first, as the list's scope says.
  const projectId = useCurrentProject((state) => state.id);
  return (
    <div className={s.page}>
      <ObservationNavigation />
      <div className={s.view}>
        <SystemOverview
          key={`${view}:${projectId}`}
          view={view}
          projectId={projectId}
          onOpenRun={(runId) => void openTarget({ kind: "run", id: runId })}
        />
      </div>
    </div>
  );
}

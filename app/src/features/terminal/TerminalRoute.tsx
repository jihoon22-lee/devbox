import { activePane } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { scopeOf, useCurrentProject } from "../projects/store";
import { SessionList } from "./SessionList";
import { inScope, useSessions } from "./useSessions";

/** What `/terminal` draws: the list beside the one body. */
export function TerminalRoute() {
  const scope = scopeOf(useCurrentProject());
  const sessions = useSessions();
  const target = useWorkbench((workbench) => activePane(workbench.layout));
  return (
    <SessionList
      sessions={inScope(sessions.items, scope)}
      scope={scope}
      loading={!sessions.data && !sessions.isError}
      failed={sessions.isError}
      focusedSession={target?.kind === "terminal" ? target.id : undefined}
      onRetry={() => void sessions.refetch()}
    />
  );
}

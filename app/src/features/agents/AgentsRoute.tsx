import { mainWindow } from "../../shell/mainWindow";
import { Banner, Button, Kbd } from "../../ui";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { openConnections } from "../connections/ConnectionsHost";
import { openSettings } from "../settings/open";
import { openWorkflows } from "../workflows/WorkflowHost";
import { openWorkspaces } from "../workspaces/WorkspaceHost";
import { AgentList } from "./AgentList";
import { useAgentsData } from "./hooks";
import { useAgentsUi } from "./ui";

export function agentsSearch(search: Record<string, unknown>) {
  return {
    id: typeof search.id === "string" && search.id.trim() ? search.id : undefined,
    view: search.view === "grid" || search.view === "history" ? search.view : "list",
  };
}

/** What `/agents` draws: the list beside the one body. */
export function AgentsRoute() {
  const data = useAgentsData("list");
  const target = useWorkbench((workbench) => activePane(workbench.layout));
  const setCreating = useAgentsUi((state) => state.setCreating);
  const page = (name: "agents-grid" | "agents-history", label: string) => (
    <Button
      size="sm"
      aria-pressed={target?.kind === "page" && target.name === name}
      onClick={() => void openTarget({ kind: "page", name })}
    >
      {label}
    </Button>
  );
  return (
    <AgentList
      data={data}
      selected={target?.kind === "agent" ? target.id : undefined}
      header={
        <>
          {page("agents-grid", "격자")}
          {page("agents-history", "지난 대화")}
          {mainWindow() && (
            <Button size="sm" onClick={() => openWorkflows()}>
              워크플로
            </Button>
          )}
          {mainWindow() && (
            <Button size="sm" onClick={() => openConnections()}>
              외부 에이전트
            </Button>
          )}
          {mainWindow() && (
            <Button size="sm" onClick={openWorkspaces}>
              공동 작업 공간
            </Button>
          )}
          <Button size="sm" variant="primary" onClick={() => setCreating(true)}>
            새 에이전트 작업 <Kbd keys={["Ctrl", "Shift", "N"]} />
          </Button>
        </>
      }
      banner={
        data.hookMissing && (
          <Banner
            tone="warn"
            actions={
              <Button size="sm" onClick={() => openSettings("agents")}>
                연결 확인
              </Button>
            }
          >
            상태 알림이 연결되지 않았습니다
          </Banner>
        )
      }
    />
  );
}

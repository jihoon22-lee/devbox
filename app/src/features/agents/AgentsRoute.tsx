import { Banner, Button, Kbd } from "../../ui";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { openSettings } from "../settings/open";
import { AgentList } from "./AgentList";
import { useAgentsData } from "./hooks";
import { useAgentsUi } from "./ui";

export function agentsSearch(search: Record<string, unknown>) {
  return {
    id: typeof search.id === "string" && search.id.trim() ? search.id : undefined,
    view: search.view === "grid" ? "grid" : "list",
  };
}

/** What `/agents` draws: the list beside the one body. */
export function AgentsRoute() {
  const data = useAgentsData();
  const target = useWorkbench((workbench) => activePane(workbench.layout));
  const setCreating = useAgentsUi((state) => state.setCreating);
  return (
    <AgentList
      data={data}
      selected={target?.kind === "agent" ? target.id : undefined}
      header={
        <>
          <Button
            size="sm"
            aria-pressed={target?.kind === "page" && target.name === "agents-grid"}
            onClick={() => void openTarget({ kind: "page", name: "agents-grid" })}
          >
            격자
          </Button>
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

import { Button, EmptyState } from "../../ui";
import { useProjectData } from "../projects/ProjectData";
import s from "./Agents.module.css";
import { QueryError } from "./detail/QueryError";
import { useAgentsUi } from "./ui";

/** The grid with no open task: its one next action. */
export function AgentEmpty() {
  const projects = useProjectData();
  const setCreating = useAgentsUi((state) => state.setCreating);
  return (
    <div className={s.emptyBody}>
      {/* Nothing else here shows a failed project list (the switcher only once opened). */}
      {projects.data ? null : <QueryError query={projects} />}
      {/* A folder of its own needs no project, so the action waits for no project list. */}
      <EmptyState
        title="열린 에이전트 작업이 없습니다"
        body="폴더나 프로젝트를 정해 에이전트 도구를 시작합니다. Ctrl+Shift+N으로도 엽니다."
        action={
          <Button variant="primary" onClick={() => setCreating(true)}>
            새 에이전트 작업
          </Button>
        }
      />
    </div>
  );
}

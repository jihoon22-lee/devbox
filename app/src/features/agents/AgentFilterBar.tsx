import { Button } from "../../ui";
import { useCurrentProject } from "../projects/store";
import s from "./Agents.module.css";
import { type AgentStateFilter, type AgentTask, isAgentFilterActive, type ToolProfile, toolLabel } from "./model";
import { useAgentsUi } from "./ui";

const STATE_OPTIONS: readonly { value: AgentStateFilter; label: string; closed?: boolean }[] = [
  { value: "all", label: "모든 상태" },
  { value: "attention", label: "입력·지시 대기" },
  { value: "running", label: "실행·준비 중" },
  { value: "review", label: "검토 대기" },
  { value: "failed", label: "실패" },
  { value: "closed", label: "닫힘", closed: true },
];

export function AgentFilterBar({
  tasks,
  profiles,
  includeClosed = true,
}: {
  tasks: AgentTask[];
  profiles?: ToolProfile[];
  includeClosed?: boolean;
}) {
  const filter = useAgentsUi((state) => state.filter);
  const setFilter = useAgentsUi((state) => state.setFilter);
  const resetFilter = useAgentsUi((state) => state.resetFilter);
  const currentProjectId = useCurrentProject((state) => state.id);
  const active = isAgentFilterActive(filter, currentProjectId);

  const profileIds = new Set<string>();
  for (const profile of profiles ?? []) profileIds.add(profile.id);
  for (const task of tasks) profileIds.add(task.profile);
  if (filter.profile) profileIds.add(filter.profile);
  const toolOptions = [...profileIds].map((id) => ({ id, label: toolLabel(profiles, id) }));
  const stateOptions = STATE_OPTIONS.filter(
    (option) => includeClosed || !option.closed || filter.state === option.value,
  );

  return (
    <div className={s.filters} role="group" aria-label="에이전트 작업 필터">
      <Button
        size="sm"
        aria-pressed={filter.currentProjectOnly && Boolean(currentProjectId)}
        disabled={!currentProjectId && !filter.currentProjectOnly}
        onClick={() => setFilter({ currentProjectOnly: !filter.currentProjectOnly })}
      >
        현재 프로젝트만
      </Button>
      <select
        className={s.filterSelect}
        aria-label="도구 필터"
        value={filter.profile}
        onChange={(event) => setFilter({ profile: event.target.value })}
      >
        <option value="">모든 도구</option>
        {toolOptions.map((tool) => (
          <option key={tool.id} value={tool.id}>
            {tool.label}
          </option>
        ))}
      </select>
      <select
        className={s.filterSelect}
        aria-label="상태 필터"
        value={filter.state}
        onChange={(event) => setFilter({ state: event.target.value as AgentStateFilter })}
      >
        {stateOptions.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      {active && (
        <Button size="sm" variant="ghost" onClick={resetFilter}>
          필터 초기화
        </Button>
      )}
    </div>
  );
}

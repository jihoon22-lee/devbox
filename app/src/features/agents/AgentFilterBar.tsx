import { useEffect } from "react";
import { Button } from "../../ui";
import { useOptionalProjectData } from "../projects/ProjectData";
import { scopeOf, useCurrentProject } from "../projects/store";
import s from "./Agents.module.css";
import {
  type AgentPlace,
  type AgentStateFilter,
  type AgentTask,
  isAgentFilterActive,
  placeProject,
  projectPlace,
  type ToolProfile,
  toolLabel,
  unresolvedProjectName,
} from "./model";
import { useAgentsUi } from "./ui";

const STATE_OPTIONS: readonly { value: AgentStateFilter; label: string; closed?: boolean }[] = [
  { value: "all", label: "모든 상태" },
  { value: "attention", label: "답할 일" },
  { value: "result", label: "새 결과" },
  { value: "estimated", label: "입력 대기 추정" },
  { value: "idle", label: "다음 지시 대기" },
  { value: "snoozed", label: "미룬 작업" },
  { value: "running", label: "실행·준비 중" },
  { value: "review", label: "검토 대기" },
  { value: "failed", label: "실패" },
  { value: "closed", label: "닫힘", closed: true },
];

/** Where the work is. A project that was removed while it was chosen gives way to everywhere. */
export function PlaceSelect({ value, onChange }: { value: AgentPlace; onChange(place: AgentPlace): void }) {
  const projects = useOptionalProjectData();
  const scope = scopeOf(useCurrentProject());
  const chosen = placeProject(value);
  const missing = chosen !== undefined && !projects?.data?.items.some((project) => project.id === chosen);
  // Only a whole list that was read says that a project is gone.
  const gone = missing && !!projects?.data && !projects.isFetching && !projects.isError;
  useEffect(() => {
    if (gone) onChange("");
  });
  return (
    <select
      className={s.filterSelect}
      aria-label="위치 필터"
      // The scope of everything is no choice of its own.
      value={value === "current" && scope.kind === "all" ? "" : value}
      onChange={(event) => onChange(event.target.value as AgentPlace)}
    >
      <option value="">모든 위치</option>
      {scope.kind !== "all" && <option value="current">지금 범위</option>}
      <option value="unlinked">프로젝트 연결 없음</option>
      {projects?.data?.items.map((project) => (
        <option key={project.id} value={projectPlace(project.id)}>
          {project.name}
        </option>
      ))}
      {missing && <option value={value}>{unresolvedProjectName(!!projects?.data)}</option>}
    </select>
  );
}

/** `used`: the profiles of what is listed, which the profile list may lack. */
export function ToolSelect({
  value,
  profiles,
  used,
  onChange,
}: {
  value: string;
  profiles?: ToolProfile[];
  used: Iterable<string>;
  onChange(profile: string): void;
}) {
  const ids = new Set([...(profiles ?? []).map((profile) => profile.id), ...used, ...(value ? [value] : [])]);
  return (
    <select
      className={s.filterSelect}
      aria-label="도구 필터"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    >
      <option value="">모든 도구</option>
      {[...ids].map((id) => (
        <option key={id} value={id}>
          {toolLabel(profiles, id)}
        </option>
      ))}
    </select>
  );
}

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
  const scope = scopeOf(useCurrentProject());
  const active = isAgentFilterActive(filter, scope);

  const stateOptions = STATE_OPTIONS.filter(
    (option) => includeClosed || !option.closed || filter.state === option.value,
  );

  return (
    <div className={s.filters} role="group" aria-label="에이전트 작업 필터">
      <PlaceSelect value={filter.place} onChange={(place) => setFilter({ place })} />
      <ToolSelect
        value={filter.profile}
        profiles={profiles}
        used={tasks.map((task) => task.profile)}
        onChange={(profile) => setFilter({ profile })}
      />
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

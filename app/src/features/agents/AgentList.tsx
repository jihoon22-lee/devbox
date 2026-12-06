import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { messageFor, messageText } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { useFirstDataPaint } from "../../shell/paintTrace";
import { Button, EmptyState, ErrorState } from "../../ui";
import { useNoRegisteredProjects } from "../projects/AddProjectAction";
import { useProjectData } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { agentTaskKeys } from "./AgentData";
import { AgentFilterBar } from "./AgentFilterBar";
import { AgentRow } from "./AgentRow";
import s from "./Agents.module.css";
import type { useAgentsData } from "./hooks";
import { type AgentTask, filterTasks, groupByUrgency, isAgentFilterActive, toolLabel } from "./model";
import { useAgentsUi } from "./ui";

export function AgentList({
  data,
  selected,
  onSelect,
  header,
  banner,
}: {
  data: ReturnType<typeof useAgentsData>;
  selected?: string;
  onSelect: (id: string) => void;
  header: ReactNode;
  banner?: ReactNode;
}) {
  const projects = useProjectData();
  const noProjects = useNoRegisteredProjects();
  const currentProjectId = useCurrentProject((state) => state.id);
  const filter = useAgentsUi((state) => state.filter);
  const resetFilter = useAgentsUi((state) => state.resetFilter);
  const resume = useRpcMutation("agents.resume");
  const qc = useQueryClient();
  const resumingRef = useRef(false);
  const mountedRef = useRef(true);
  const [resumingLost, setResumingLost] = useState(false);
  const [bulkError, setBulkError] = useState<string | null>(null);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const names = new Map((projects.data?.items ?? []).map((p) => [p.id, p.name]));
  const error = data.list.error && messageFor(data.list.error.code, data.list.error.detail);
  const metricsError = data.statsError ?? data.resourcesError;
  const filterActive = isAgentFilterActive(filter, currentProjectId);
  const groups = filterActive
    ? groupByUrgency(filterTasks(data.tasks, filter, currentProjectId), data.now)
    : data.groups;
  const showFilters = data.tasks.length > 0 || filterActive;
  // SC2 cold start ends when the default first screen shows its list or empty state, not at transport readiness.
  useFirstDataPaint(Boolean(data.list.data && !error));
  const resumeAllLost = async (lost: AgentTask[]) => {
    if (resumingRef.current || lost.length === 0) return;
    resumingRef.current = true;
    setResumingLost(true);
    setBulkError(null);
    let failedCount = 0;
    try {
      for (const task of lost) {
        if (!mountedRef.current) break;
        try {
          const updated = await resume.mutateAsync({ id: task.id });
          qc.setQueryData(["agents.get", { id: task.id }], updated);
          for (const queryKey of agentTaskKeys(task.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
        } catch {
          failedCount += 1;
        }
      }
      if (mountedRef.current && failedCount > 0) {
        setBulkError(`끊긴 작업 ${lost.length}개 중 ${failedCount}개를 재개하지 못했습니다.`);
      }
    } finally {
      resumingRef.current = false;
      if (mountedRef.current) setResumingLost(false);
    }
  };
  return (
    <div className={s.list}>
      <div className={s.header}>{header}</div>
      {showFilters && <AgentFilterBar tasks={data.tasks} profiles={data.profiles.data?.items} />}
      {banner}
      {error && (
        <ErrorState
          title={error.title}
          diagnosticId={data.list.error?.diagnosticId}
          action={
            <Button size="sm" onClick={() => void data.list.refetch()}>
              다시 확인
            </Button>
          }
        />
      )}
      {!data.list.data && !error && <p role="status">에이전트 작업을 불러오는 중…</p>}
      {metricsError && (
        <p role="status">
          {messageText(metricsError.code, metricsError.detail, metricsError.diagnosticId)} 자원과 변경 정보는 다시
          확인됩니다.
        </p>
      )}
      {bulkError && <p role="alert">{bulkError}</p>}
      {/* [프로젝트 추가] and [새 작업] are the body's action (AgentEmpty), so a collapsed list does not hide them. */}
      {data.list.data &&
        !error &&
        groups.length === 0 &&
        (filterActive && data.groups.length > 0 ? (
          <EmptyState
            title="조건에 맞는 에이전트 작업이 없습니다"
            action={
              <Button size="sm" onClick={resetFilter}>
                필터 초기화
              </Button>
            }
          />
        ) : (
          <EmptyState
            title="에이전트 작업이 없습니다"
            body={
              noProjects
                ? "프로젝트를 추가한 뒤 새 작업을 만들 수 있습니다."
                : "새 작업으로 도구와 지시문을 선택하세요."
            }
          />
        ))}
      {groups.map((group) => {
        const lost =
          group.key === "failed" ? group.items.filter((task) => task.reason === "session_lost" && task.sessionId) : [];
        return (
          <section key={group.key} aria-label={group.label} className={s.group}>
            <div className={s.groupHeader}>
              <h2>
                {group.label} · {group.items.length}
              </h2>
              {lost.length > 0 && (
                <Button size="sm" disabled={resumingLost} onClick={() => void resumeAllLost(lost)}>
                  {resumingLost ? "재개 중…" : `끊긴 작업 재개 (${lost.length})`}
                </Button>
              )}
            </div>
            {group.items.map((task) => (
              <AgentRow
                key={task.id}
                task={task}
                selected={task.id === selected}
                now={data.now}
                projectName={names.get(task.projectId) ?? "프로젝트를 찾을 수 없음"}
                toolName={toolLabel(data.profiles.data?.items, task.profile)}
                stats={data.stats.get(task.id)}
                resources={data.resources.get(task.id)}
                latestTest={data.latestTests.get(task.id)}
                onSelect={onSelect}
              />
            ))}
          </section>
        );
      })}
    </div>
  );
}

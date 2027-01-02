import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { messageFor, messageText } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { useFirstDataPaint } from "../../shell/paintTrace";
import { Button, EmptyState, ErrorState } from "../../ui";
import { useProjectData } from "../projects/ProjectData";
import { scopeOf, useCurrentProject } from "../projects/store";
import { useGroupedOrder } from "../rowOrder";
import { agentTaskKeys } from "./AgentData";
import { AgentFilterBar } from "./AgentFilterBar";
import { AgentRow, FocusLeftContext } from "./AgentRow";
import s from "./Agents.module.css";
import type { useAgentsData } from "./hooks";
import { bucket } from "./inbox";
import { type AgentTask, filterTasks, groupByUrgency, isAgentFilterActive, taskPlace, toolLabel } from "./model";
import { useTerminalResume } from "./past/ResumeTerminal";
import { useAgentsUi } from "./ui";

export function AgentList({
  data,
  selected,
  header,
  banner,
}: {
  data: ReturnType<typeof useAgentsData>;
  selected?: string;
  header: ReactNode;
  banner?: ReactNode;
}) {
  const projects = useProjectData();
  const scope = scopeOf(useCurrentProject());
  const filter = useAgentsUi((state) => state.filter);
  const resetFilter = useAgentsUi((state) => state.resetFilter);
  const resume = useTerminalResume();
  const qc = useQueryClient();
  const resumingRef = useRef(false);
  const mountedRef = useRef(true);
  const focusLeft = useRef<string>(undefined);
  // After the rows of the same update: a task that is not listed any more takes no focus when it comes back.
  useLayoutEffect(() => {
    focusLeft.current = undefined;
  });
  const [resumingLost, setResumingLost] = useState(false);
  const [bulkError, setBulkError] = useState<string | null>(null);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const error = data.list.error && messageFor(data.list.error.code, data.list.error.detail);
  const metricsError = data.statsError ?? data.resourcesError;
  const filterActive = isAgentFilterActive(filter, scope);
  const matches = filterActive ? groupByUrgency(filterTasks(data.tasks, filter, scope), data.now) : data.groups;
  const order = useGroupedOrder(
    matches,
    (task) => task.id,
    JSON.stringify([filter, filter.place === "current" && scope]),
    selected,
  );
  // A keyboard shortcut or another pane can select a task without touching the row.
  const lastSelection = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (!selected) lastSelection.current = undefined;
    else if (lastSelection.current !== selected && matches.some((g) => g.items.some((task) => task.id === selected))) {
      lastSelection.current = selected;
      order.hold();
    }
  });
  // A held section describes where tasks started, not which actions they support now.
  const lost = order.groups.flatMap((group) =>
    group.items.filter((task) => bucket(task) === "failed" && task.reason === "session_lost" && task.sessionId),
  );
  const lostSection = lost.length ? order.groups.find((group) => group.items.includes(lost[0]!)) : undefined;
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
          const updated = await resume.run(task);
          if (!updated) break;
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
    <div className={s.list} data-agent-list="">
      <div className={s.header}>{header}</div>
      {showFilters && <AgentFilterBar tasks={data.tasks} profiles={data.profiles.data?.items} />}
      {resume.dialog}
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
      {data.list.data &&
        !error &&
        matches.length === 0 &&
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
          <EmptyState title="에이전트 작업이 없습니다" body="새 에이전트 작업으로 도구와 지시문을 선택하세요." />
        ))}
      <FocusLeftContext value={focusLeft}>
        {order.groups.map((group) => {
          const moved = group.items.some((task) => bucket(task) !== group.key);
          const label = moved ? `고정 당시 ${group.label}` : group.label;
          return (
            <section
              {...order.handlers}
              onFocusCapture={() => {
                // Restoring a moved row's focus on resume is not a new interaction.
                if (!focusLeft.current) order.hold();
              }}
              key={group.key}
              aria-label={label}
              className={s.group}
            >
              <div className={s.groupHeader}>
                <h2>
                  {label} · {group.items.length}
                </h2>
                {group === lostSection && (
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
                  place={taskPlace(task, projects.data?.items, home)}
                  toolName={toolLabel(data.profiles.data?.items, task.profile)}
                  stats={data.stats.get(task.id)}
                  resources={data.resources.get(task.id)}
                />
              ))}
            </section>
          );
        })}
      </FocusLeftContext>
      {order.controls}
    </div>
  );
}

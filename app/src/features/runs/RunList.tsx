import type {
  ContainerInfo,
  ContainersResult,
  Definition,
  Run,
  ScheduleDef,
  ScheduleLast,
  ScheduleStatus,
  TrustPreviewStatus,
} from "../../rpc/gen/rpc";
import { Button, Menu, StatusDot } from "../../ui";
import { DataTable } from "../../ui/DataTable";
import { openItems, rowOpener } from "../../workbench/menus";
import { ContainerList } from "./ContainerList";
import s from "./RunsPage.module.css";
import { liveRun, resultLabel, runStateLabel, runTone, scheduleResultLabel } from "./runPresentation";
/** What the active pane shows, so that its row can be marked. */
export interface ActiveRow {
  runId?: string;
  /** The definition of that run, when it is one of this project's. */
  defId?: string;
  containerId?: string;
}
/** A stable callback: a marked row is brought into view once, when it appears. */
const bringIntoView = (node: HTMLElement | null) => node?.scrollIntoView?.({ block: "nearest" });
export function definitionNeedsTrust(definition: Definition, definitions: Definition[], status: TrustPreviewStatus) {
  if (status !== "approval_required") return false;
  const visited = new Set<string>();
  const check = (row: Definition): boolean => {
    if (visited.has(row.def.id)) return false;
    visited.add(row.def.id);
    if (row.source === "projectFile") return true;
    const ids = row.def.kind === "schedule" ? [row.def.task] : row.def.dependsOn;
    return ids.some((id) => {
      const dependency = definitions.find((d) => d.def.id === id);
      return dependency ? check(dependency) : false;
    });
  };
  return check(definition);
}
export function RunList({
  projectId,
  definitions,
  runs,
  containers,
  schedules,
  trust,
  active = {},
  revealed,
  busy,
  onAction,
  onStopOrphan,
  onEdit,
  onDelete,
  onContainerAction,
}: {
  projectId: string;
  definitions: Definition[];
  runs: Run[];
  containers?: ContainersResult;
  schedules: ScheduleStatus[];
  trust: TrustPreviewStatus;
  active?: ActiveRow;
  /** The definition an address pointed at. */
  revealed?: string;
  busy: boolean;
  onAction: (action: "start" | "stop" | "restart", definition: Definition, run?: Run) => void;
  onStopOrphan: (run: Run) => void;
  onEdit: (definition: Definition) => void;
  onDelete?: (definition: Definition, run?: Run) => void;
  onContainerAction: (action: "start" | "stop" | "restart", container: ContainerInfo) => void;
}) {
  // The daemon adds live services whose definition is gone; every other run has its definition row.
  const orphans = runs.filter((run) => !definitions.some((row) => row.def.id === run.defId));
  return (
    <div className={s.listGroups}>
      {(
        [
          ["service", "서비스"],
          ["task", "작업"],
          ["schedule", "예약"],
        ] as const
      ).map(([kind, label]) => {
        const rows = definitions.filter((row) => row.def.kind === kind);
        return (
          <section key={kind} aria-label={label}>
            <h3>
              {label} <small>{rows.length}</small>
            </h3>
            {rows.length === 0 ? (
              <p className={s.muted}>등록된 {label} 없음</p>
            ) : (
              <DataTable
                label={`${label} 목록`}
                rows={rows}
                rowKey={(row) => row.def.id}
                columns={[
                  {
                    key: "name",
                    title: "이름 · 상태",
                    render: (row) => {
                      const run = runs.find((run) => run.defId === row.def.id);
                      const schedule = schedules.find((item) => item.id === row.def.id);
                      const marked = revealed === row.def.id;
                      const mark = marked ? { ref: bringIntoView, "aria-current": "true" as const } : {};
                      const name = (
                        <>
                          <StatusDot tone={runTone(run)} label={run ? runStateLabel[run.state] : "미실행"} />
                          <span className={s.runName}>{row.def.id}</span>
                        </>
                      );
                      return (
                        <div className={s.rowSummary}>
                          {run ? (
                            <Button
                              variant="ghost"
                              size="sm"
                              title={row.def.id}
                              aria-label={`${row.def.id} 로그`}
                              aria-pressed={active.defId === row.def.id}
                              {...mark}
                              {...rowOpener({ kind: "run", id: run.id })}
                            >
                              {name}
                            </Button>
                          ) : (
                            // A schedule has no run of its own: its task's row has them.
                            <span
                              className={s.unstarted}
                              title={row.def.kind === "schedule" ? row.def.id : "아직 실행하지 않았습니다"}
                              {...mark}
                            >
                              {name}
                            </span>
                          )}
                          {row.def.kind === "schedule" ? (
                            <>
                              <ScheduleLine schedule={row.def} last={schedule?.last} />
                              <span>
                                {sourceLabel(row)}
                                {schedule && ` · 다음 ${schedule.next ?? "없음"}`}
                              </span>
                            </>
                          ) : (
                            <span>
                              {sourceLabel(row)} · {resultLabel(run)} · 재시작 {run?.restarts ?? 0}회
                            </span>
                          )}
                          {definitionNeedsTrust(row, definitions, trust) && (
                            <span className={s.warning}>실행 전 승인 필요</span>
                          )}
                        </div>
                      );
                    },
                  },
                  {
                    key: "actions",
                    title: "동작",
                    render: (row) => {
                      const run = runs.find((run) => run.defId === row.def.id);
                      const live = liveRun(run);
                      const primary = live ? "중지" : "시작";
                      return (
                        <div className={s.actions}>
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() => onAction(live ? "stop" : "start", row, run)}
                            aria-label={`${row.def.id} ${primary}`}
                          >
                            {primary}
                          </Button>
                          <Menu
                            trigger={
                              <Button size="sm" variant="ghost" disabled={busy} aria-label={`${row.def.id} 더 보기`}>
                                더 보기
                              </Button>
                            }
                            items={[
                              ...(run ? openItems({ kind: "run", id: run.id }) : []),
                              { label: "재시작", disabled: !run, onSelect: () => onAction("restart", row, run) },
                              { label: "수정", afterClose: true, onSelect: () => onEdit(row) },
                              ...(onDelete
                                ? [
                                    {
                                      label: "삭제",
                                      danger: true,
                                      disabled: row.def.kind === "service" && live,
                                      afterClose: true,
                                      onSelect: () => onDelete(row, run),
                                    },
                                  ]
                                : []),
                            ]}
                          />
                        </div>
                      );
                    },
                  },
                ]}
              />
            )}
            {kind === "service" && (
              <OrphanRuns runs={orphans} activeId={active.runId} busy={busy} onStop={onStopOrphan} />
            )}
          </section>
        );
      })}
      <ContainerList
        result={containers}
        projectId={projectId}
        activeId={active.containerId}
        busy={busy}
        onAction={onContainerAction}
      />
    </div>
  );
}
const sourceLabel = (row: Definition) => (row.source === "projectFile" ? "프로젝트 파일" : "이 PC");
/** When a schedule runs what, and how it went the last time. Cut off where the list ends. */
function ScheduleLine({ schedule, last }: { schedule: ScheduleDef; last?: ScheduleLast | null }) {
  const result = last ? ` · 최근 ${scheduleResultLabel[last.result]}` : "";
  const text = `예약 ${schedule.cron} · ${schedule.tz ?? "현지 시간"} · 작업 ${schedule.task}${result}`;
  return (
    <span className={s.scheduleLine} title={text}>
      {text}
    </span>
  );
}
const processLabel = (run: Run) => (run.pid == null ? `실행 ID ${run.id}` : `PID ${run.pid}`);
/** Without a definition a service can no longer start, so only its log and stop remain. */
function OrphanRuns({
  runs,
  activeId,
  busy,
  onStop,
}: {
  runs: Run[];
  activeId?: string;
  busy: boolean;
  onStop: (run: Run) => void;
}) {
  if (runs.length === 0) return null;
  // Runs of one definition id (for example in two worktrees) are also named by their process.
  const name = (run: Run) =>
    runs.some((other) => other.id !== run.id && other.defId === run.defId)
      ? `${run.defId} ${processLabel(run)}`
      : run.defId;
  return (
    <section aria-label="정의 없는 실행">
      <h4>
        정의 없는 실행 <small>{runs.length}</small>
      </h4>
      <DataTable
        label="정의 없는 실행 목록"
        rows={runs}
        rowKey={(run) => run.id}
        columns={[
          {
            key: "name",
            title: "이름 · 상태",
            render: (run) => (
              <div className={s.rowSummary}>
                <Button
                  variant="ghost"
                  size="sm"
                  title={run.defId}
                  aria-label={`${name(run)} 로그`}
                  aria-pressed={activeId === run.id}
                  {...rowOpener({ kind: "run", id: run.id })}
                >
                  <StatusDot tone={runTone(run)} label={runStateLabel[run.state]} />
                  <span className={s.runName}>{run.defId}</span>
                </Button>
                <span>
                  정의 없음 · {processLabel(run)} · {resultLabel(run)} · 재시작 {run.restarts}회
                </span>
              </div>
            ),
          },
          {
            key: "actions",
            title: "동작",
            render: (run) => (
              <div className={s.actions}>
                <Button
                  size="sm"
                  disabled={busy || !liveRun(run)}
                  onClick={() => onStop(run)}
                  aria-label={`${name(run)} 중지`}
                >
                  중지
                </Button>
              </div>
            ),
          },
        ]}
      />
    </section>
  );
}

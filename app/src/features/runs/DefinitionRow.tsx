import { memo } from "react";
import type { AgentTask, OverviewRow, OverviewRun, Run } from "../../rpc/gen/rpc";
import { Button, Menu, StatusDot } from "../../ui";
import { openItems, rowOpener } from "../../workbench/menus";
import { rowKey, shortId } from "./overview";
import s from "./RunsPage.module.css";
import { dayText, liveRun, runPlace, runStateLabel, runTone, scheduleResultText } from "./runPresentation";

/** What a row's buttons do. One object for the life of the list, so that rows stay memoized. */
export interface RowHandlers {
  start(row: OverviewRow): void;
  stop(run: Run, undoable: boolean): void;
  restart(run: Run): void;
  edit(row: OverviewRow): void;
  /** Shows what a personal schedule runs, to be confirmed. */
  review(row: OverviewRow): void;
  remove(row: OverviewRow): void;
}

/** A stable callback: a marked row is brought into view once, when it appears. */
export const bringIntoView = (node: HTMLElement | null) => node?.scrollIntoView?.({ block: "nearest" });

/** A schedule shows how its last start went; the others, their run. */
function scheduleTone(row: OverviewRow): { tone: "idle" | "progress" | "ok" | "danger"; label: string } {
  const result = row.schedule?.last?.result;
  if (!result) return { tone: "idle", label: "미실행" };
  const tone =
    result === "claimed" || result === "running"
      ? "progress"
      : result === "failed"
        ? "danger"
        : result === "succeeded"
          ? "ok"
          : "idle";
  return { tone, label: scheduleResultText(result, row.owner) };
}

export const DefinitionName = memo(function DefinitionName({
  row,
  label,
  line,
  next,
  pressed,
  revealed,
  expanded,
  tasks,
  home,
  busy,
  onToggle,
  onStop,
}: {
  row: OverviewRow;
  label: string;
  line: string;
  /** The next time `line` gives. */
  next?: number;
  pressed: boolean;
  revealed: boolean;
  expanded: boolean;
  tasks: readonly AgentTask[];
  home?: string;
  busy: boolean;
  onToggle: (key: string) => void;
  onStop: RowHandlers["stop"];
}) {
  const run = row.run?.run;
  const runId = row.schedule ? row.schedule.last?.runId : run?.id;
  const mark = revealed ? { ref: bringIntoView, "aria-current": "true" as const } : {};
  const dot = row.schedule
    ? scheduleTone(row)
    : { tone: runTone(run), label: run ? runStateLabel[run.state] : "미실행" };
  // A daemon that ended during the start leaves no run, and nobody knows what had started.
  const unstarted = row.schedule?.last?.result === "unknown" ? dot.label : "아직 실행하지 않았습니다";
  const name = (
    <>
      <StatusDot tone={dot.tone} label={dot.label} />
      <span className={s.runName}>{row.id}</span>
    </>
  );
  return (
    <div className={s.rowSummary}>
      {runId ? (
        <Button
          variant="ghost"
          size="sm"
          key={runId}
          title={label}
          aria-label={`${label} 로그`}
          aria-pressed={pressed}
          {...mark}
          {...rowOpener({ kind: "run", id: runId })}
        >
          {name}
        </Button>
      ) : (
        <span className={s.unstarted} title={label === row.id ? unstarted : `${label} · ${unstarted}`} {...mark}>
          {name}
        </span>
      )}
      <span
        title={
          next === undefined
            ? undefined
            : `다음 ${dayText(next, row.schedule?.cron)} = ${new Date(next).toISOString()} (UTC)`
        }
      >
        {line}
      </span>
      {row.definition.state === "known" && row.definition.needsApproval && (
        <span className={s.warning}>실행 전 승인 필요</span>
      )}
      {row.otherCount > 0 && (
        <>
          <Button size="sm" variant="ghost" aria-expanded={expanded} onClick={() => onToggle(rowKey(row))}>
            실행 중 {row.otherCount}개 더
          </Button>
          {expanded && <OtherRuns row={row} label={label} tasks={tasks} home={home} busy={busy} onStop={onStop} />}
        </>
      )}
    </div>
  );
});

/** The live runs of a definition besides the one its row stands for. */
function OtherRuns({
  row,
  label,
  tasks,
  home,
  busy,
  onStop,
}: {
  row: OverviewRow;
  label: string;
  tasks: readonly AgentTask[];
  home?: string;
  busy: boolean;
  onStop: RowHandlers["stop"];
}) {
  const text = ({ run, folder }: OverviewRun) =>
    [`실행 ${shortId(run.id)}`, dayText(run.startedMs), runPlace(folder, tasks, home)].filter(Boolean).join(" · ");
  return (
    <ul className={s.others}>
      {row.others.map((other) => (
        <li key={other.run.id}>
          <span>{text(other)}</span>
          <Button
            size="sm"
            variant="ghost"
            aria-label={`${label} 실행 ${shortId(other.run.id)} 로그`}
            {...rowOpener({ kind: "run", id: other.run.id })}
          >
            로그
          </Button>
          <Button
            size="sm"
            disabled={busy}
            aria-label={`${label} 실행 ${shortId(other.run.id)} 중지`}
            onClick={() => onStop(other.run, true)}
          >
            중지
          </Button>
        </li>
      ))}
      {row.otherCount > row.others.length && <li>나머지는 실행 칸의 [지난 실행]에서 볼 수 있습니다.</li>}
    </ul>
  );
}

export const DefinitionActions = memo(function DefinitionActions({
  row,
  label,
  busy,
  handlers,
}: {
  row: OverviewRow;
  label: string;
  busy: boolean;
  handlers: RowHandlers;
}) {
  const run = row.run?.run;
  const live = liveRun(run);
  const primary = live ? "중지" : "시작";
  const consent = row.schedule?.consent;
  return (
    <div className={s.actions}>
      {consent === "changed" && (
        <Button size="sm" aria-label={`${label} 확인하기`} onClick={() => handlers.review(row)}>
          확인하기
        </Button>
      )}
      <Button
        size="sm"
        disabled={busy}
        key={JSON.stringify([primary, row.owner, live ? run?.id : (row.schedule?.task ?? row.id)])}
        aria-label={`${label} ${primary}`}
        onClick={() => (live && run ? handlers.stop(run, true) : handlers.start(row))}
      >
        {primary}
      </Button>
      <Menu
        key={JSON.stringify([run?.id, row.schedule?.task, row.schedule?.last?.runId])}
        trigger={
          <Button size="sm" variant="ghost" disabled={busy} aria-label={`${label} 더 보기`}>
            더 보기
          </Button>
        }
        items={[
          ...(run ? openItems({ kind: "run", id: run.id }) : []),
          { label: "재시작", disabled: !run, onSelect: () => run && handlers.restart(run) },
          ...(consent ? [{ label: "예약 사용…", afterClose: true, onSelect: () => handlers.review(row) }] : []),
          { label: "수정", afterClose: true, onSelect: () => handlers.edit(row) },
          {
            label: "삭제",
            danger: true,
            disabled: row.group === "service" && live,
            afterClose: true,
            onSelect: () => handlers.remove(row),
          },
        ]}
      />
    </div>
  );
});

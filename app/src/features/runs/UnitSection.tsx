import type { RpcError } from "../../rpc/client";
import type { UnitsResult, UnitsUnavailableReason, UserUnitInfo } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Banner, Button, StatusDot } from "../../ui";
import { DataTable } from "../../ui/DataTable";
import type { Scope } from "../projects/store";
import { useLastRead, useReadError } from "./lastRead";
import type { OwnerProject } from "./overview";
import s from "./RunsPage.module.css";
import type { RunFilter } from "./runFilterStore";
import { clockText, dayText } from "./runPresentation";
import { openSystem } from "./systemView";
import { UnitsUnavailable, unitStateLabel, unitStateWord, unitsReadError } from "./UserUnits";

export interface UnitsRead {
  /** The last listing of the user manager. Absent while it never gave one. */
  data?: UnitsResult;
  readMs?: number;
  /** The last read ended with this. */
  error?: RpcError;
  /** The user manager cannot be asked. */
  unavailable?: { reason?: UnitsUnavailableReason };
  retry(): void;
}

/** The user's own units, read every 10 seconds. Nothing here acts on a unit. */
export function useUnits(enabled: boolean): UnitsRead {
  // Stale at once: a list shown again reads now, not after an interval.
  const query = useRpcQuery("observe.units", {}, { enabled, refetchInterval: 10_000, staleTime: 0 });
  const error = useReadError(query);
  const last = useLastRead("units", query.data?.available ? query.data : undefined, query.dataUpdatedAt);
  return {
    ...last,
    error,
    unavailable: query.data && !query.data.available ? { reason: query.data.reason } : undefined,
    retry: () => void query.refetch(),
  };
}

export interface UnitRows {
  rows: UserUnitInfo[];
  /** [미연결] without the project list: which units have no project is not known. */
  unknown: boolean;
}

function filterState(unit: UserUnitInfo): RunFilter["state"] {
  const word = unitStateWord(unit);
  if (word === "실행 중" || word === "시작 중" || word === "재시작 중" || word === "중지 중") return "live";
  return word === "실패" || word === "unit 파일 오류" ? "failed" : "other";
}

export function unitView(
  data: UnitsResult | undefined,
  scope: Scope,
  text: string,
  state: RunFilter["state"],
): UnitRows {
  const unverified = !!data?.projectsUnavailable;
  const unknown = unverified && scope.kind === "unlinked";
  const needle = text.trim().toLowerCase();
  const rows = (unknown ? [] : (data?.items ?? [])).filter(
    (unit) =>
      (unverified || scope.kind === "all"
        ? true
        : scope.kind === "project"
          ? unit.projectId === scope.id
          : !unit.projectId) &&
      (!needle || unit.name.toLowerCase().includes(needle)) &&
      (!state || filterState(unit) === state),
  );
  return { rows, unknown };
}

/** The last group of the run list. Only a name can be pressed: it opens the system pane. */
export function UnitSection({
  read: { data, readMs, error, unavailable, retry },
  view: { rows, unknown },
  projects,
}: {
  read: UnitsRead;
  view: UnitRows;
  projects: readonly OwnerProject[];
}) {
  const failure = error && unitsReadError(error);
  if (!failure && !unavailable && !unknown && !data?.truncated && !rows.length) return null;
  const table = rows.length > 0 && <UnitTable rows={rows} projects={projects} />;
  return (
    <section aria-label="사용자 서비스">
      <h3>
        사용자 서비스{" "}
        {data && !unknown && (!(failure || unavailable) || rows.length > 0) && <small>{rows.length}</small>}
      </h3>
      {failure && (
        <Banner
          tone="warn"
          actions={
            <Button size="sm" onClick={retry}>
              다시 시도
            </Button>
          }
        >
          <div>{failure.title}</div>
          {failure.next}
        </Banner>
      )}
      {unavailable && <UnitsUnavailable reason={unavailable.reason} />}
      {(failure || unavailable) && rows.length > 0 && readMs !== undefined && (
        <p className={s.muted}>{clockText(readMs)}에 읽은 목록입니다.</p>
      )}
      {data?.truncated && <p className={s.muted}>서비스와 타이머가 많아 일부만 표시합니다.</p>}
      {unknown && <p className={s.muted}>프로젝트 목록을 읽지 못해 어느 서비스가 미연결인지 알 수 없습니다.</p>}
      {data?.projectsUnavailable && table ? (
        <>
          <h4>소속 확인 불가 {rows.length}개</h4>
          {table}
        </>
      ) : (
        table
      )}
    </section>
  );
}

function UnitTable({ rows, projects }: { rows: UserUnitInfo[]; projects: readonly OwnerProject[] }) {
  return (
    <DataTable
      label="사용자 서비스 목록"
      rows={rows}
      rowKey={(unit) => unit.name}
      columns={[
        {
          key: "name",
          title: "이름 · 상태",
          render: (unit) => {
            const state = filterState(unit);
            const line = [
              unit.kind === "timer" ? "타이머" : "서비스",
              unitStateLabel(unit),
              unit.nextElapseMs !== undefined && `다음 ${dayText(unit.nextElapseMs)}`,
              unit.projectId && (projects.find((item) => item.id === unit.projectId)?.name ?? unit.projectId),
            ];
            return (
              <div className={s.rowSummary}>
                <Button
                  variant="ghost"
                  size="sm"
                  key={JSON.stringify([unit.name, unit.projectId])}
                  title={unit.name}
                  aria-label={unit.name}
                  onClick={() => openSystem("units")}
                >
                  <StatusDot
                    tone={state === "live" ? "ok" : state === "failed" ? "danger" : "idle"}
                    label={unitStateLabel(unit)}
                  />
                  <span className={s.runName}>{unit.name}</span>
                </Button>
                <span>{line.filter(Boolean).join(" · ")}</span>
              </div>
            );
          },
        },
      ]}
    />
  );
}

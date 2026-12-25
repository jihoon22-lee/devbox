import type { ContainerPorts } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { Button, ErrorState } from "../../ui";
import { portsUnread } from "./dockerText";
import { type ObservationView, observationLabels } from "./ObservationNavigation";
import { PortsTable, ProcessesTable } from "./ObservationTables";
import { useProcessTermination } from "./ProcessTermination";
import { clockText } from "./runPresentation";
import { gigabytes, memoryLabel, useFreshPorts, usePortList, useSystemMetrics } from "./systemMetrics";
import { UserUnits, unitsReadError } from "./UserUnits";

/** Why container ports are missing, and when the containers were last read if Docker ever answered. */
function PortsUnread({ containers: { state, readMs } }: { containers: ContainerPorts }) {
  const why = portsUnread[state];
  if (!why) return null;
  return (
    <>
      <p>{why}</p>
      {readMs !== undefined && <p>컨테이너를 마지막으로 읽은 시각은 {clockText(readMs)}입니다.</p>}
    </>
  );
}

export function SystemOverview({ view, projectId }: { view: ObservationView; projectId?: string }) {
  const { system } = useSystemMetrics(view);
  useFreshPorts(view === "ports");
  const ports = usePortList(view === "ports");
  const visible = usePageVisible();
  const processes = useRpcQuery(
    "observe.processes",
    { projectId: projectId ?? null },
    {
      enabled: visible && view === "processes",
      refetchInterval: visible ? 3000 : false,
      refetchIntervalInBackground: true,
      staleTime: 0,
    },
  );
  const units = useRpcQuery(
    "observe.units",
    {},
    {
      enabled: visible && view === "units",
      refetchInterval: visible ? 3000 : false,
      refetchIntervalInBackground: true,
      staleTime: 0,
    },
  );
  const actions = useProcessTermination();
  const query = view === "system" ? system : view === "ports" ? ports : view === "units" ? units : processes;
  const unitsError = view === "units" && units.error ? unitsReadError(units.error) : undefined;
  return (
    <section tabIndex={-1} style={{ padding: "var(--space-4)", overflow: "auto" }} aria-label={observationLabels[view]}>
      <h2>{observationLabels[view]}</h2>
      {actions.feedback}
      {view === "processes" && (
        <p>
          {projectId
            ? "현재 프로젝트 관련 프로세스를 먼저 표시하고, 나머지는 CPU 사용량 상위 50개를 표시합니다."
            : "개인 실행의 프로세스를 먼저, 나머지는 CPU 사용량이 높은 순서로 모두 50개까지 표시합니다."}
        </p>
      )}
      {view === "ports" && projectId && <p>현재 프로젝트 관련 포트를 먼저 표시합니다.</p>}
      {query.isError && (
        <ErrorState
          title={
            unitsError?.title ??
            (view === "system"
              ? "WSL 리소스를 불러오지 못했습니다"
              : view === "ports"
                ? "포트를 불러오지 못했습니다"
                : "프로세스를 불러오지 못했습니다")
          }
          action={
            <>
              {unitsError?.next}
              <Button onClick={() => void query.refetch()}>다시 시도</Button>
            </>
          }
        />
      )}
      {view === "ports" ? (
        // A re-read that failed says so above and keeps what was read.
        ports.data ? (
          <>
            <PortsUnread containers={ports.data.containers} />
            {ports.data.projectsUnavailable && <p>프로젝트 목록을 읽지 못해 소속을 표시할 수 없습니다.</p>}
            {ports.data.items.length ? (
              <PortsTable ports={ports.data.items} actions={actions} projectId={projectId} />
            ) : (
              <p>
                {portsUnread[ports.data.containers.state] ? "호스트에 열린 포트가 없습니다." : "열린 포트가 없습니다."}
              </p>
            )}
          </>
        ) : (
          ports.isPending && <p role="status">불러오는 중…</p>
        )
      ) : query.isError ? null : query.isPending ? (
        <p role="status">불러오는 중…</p>
      ) : view === "system" && system.data ? (
        <dl>
          <dt>메모리 사용</dt>
          <dd>{memoryLabel(system.data)}</dd>
          <dt>스왑 사용</dt>
          <dd>
            {gigabytes(system.data.swapUsedBytes)}/{gigabytes(system.data.swapTotalBytes)}GB
          </dd>
          <dt>CPU 대기 비율 (최근 10초)</dt>
          <dd>{system.data.cpuPressure?.some ? `${system.data.cpuPressure.some.avg10}%` : "정보 없음"}</dd>
          <dt>메모리 대기 비율 (최근 10초)</dt>
          <dd>{system.data.memoryPressure?.some ? `${system.data.memoryPressure.some.avg10}%` : "정보 없음"}</dd>
          <dt>입출력 대기 비율 (최근 10초)</dt>
          <dd>{system.data.ioPressure?.some ? `${system.data.ioPressure.some.avg10}%` : "정보 없음"}</dd>
          <dt>홈 디스크 사용</dt>
          <dd>
            {system.data.homeFilesystem
              ? `${gigabytes(system.data.homeFilesystem.usedBytes)}/${gigabytes(system.data.homeFilesystem.totalBytes)}GB`
              : "정보 없음"}
          </dd>
        </dl>
      ) : view === "units" ? (
        units.data && <UserUnits result={units.data} projectId={projectId} />
      ) : processes.data?.length ? (
        <ProcessesTable processes={processes.data} actions={actions} />
      ) : (
        <p>프로세스가 없습니다.</p>
      )}
    </section>
  );
}

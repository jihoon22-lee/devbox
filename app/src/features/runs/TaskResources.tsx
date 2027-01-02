import { useState } from "react";
import type { ResourceSample, TaskResources, TaskResourcesQuery } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { usePageVisible, useVisibleClock } from "../../shell/visibility";
import { Button, Dialog } from "../../ui";
import { shown } from "../agents/chat/unseen";
import { useSystemMetrics } from "./systemMetrics";
import s from "./TaskResources.module.css";

type Target = { target: TaskResourcesQuery; label: string };
const kind = { agent: "에이전트", terminal: "터미널", run: "실행", unit: "사용자 서비스" };
const owner = {
  scope: "도구 실행 범위",
  unit: "서비스 단위",
  session: "터미널 세션",
  none: "귀속을 확인할 수 없습니다.",
};
const pollMs = 3000;
const staleMs = 10000;
const percent = (n?: number | null) => (n == null ? "측정 불가" : n.toFixed(1) + "%");
const memory = (bytes?: number | null) =>
  bytes == null
    ? "측정 불가"
    : Math.abs(bytes) >= 1024 ** 3
      ? (bytes / 1024 ** 3).toFixed(2) + " GiB"
      : (bytes / 1024 ** 2).toFixed(1) + " MiB";
const time = (ms: number) => new Date(ms).toLocaleTimeString("ko-KR", { hour12: false });
const signed = (n: number, format: (n: number) => string) => (n > 0 ? "+" : "") + format(n);

// The query is mounted only inside an explicitly opened dialog.
export function ResourceButton({ target, label }: Target) {
  const [open, show] = useState(false);
  return (
    <>
      <Button size="sm" aria-label={shown(label) + " 자원 상세"} onClick={() => show(true)}>
        자원 상세
      </Button>
      {open && <ResourcePanel target={target} label={label} close={() => show(false)} />}
    </>
  );
}
function Trend({ points, field }: { points: ResourceSample[]; field: "cpuPercent" | "memoryBytes" }) {
  const title = field === "cpuPercent" ? "CPU" : "메모리";
  const format = field === "cpuPercent" ? percent : memory;
  const last = points.at(-1)?.[field];
  const values = points.flatMap((row) => row[field] ?? []);
  const peak = values.length ? Math.max(...values) : null;
  const from = points[0]?.atMs ?? 0;
  const span = Math.max(1, (points.at(-1)?.atMs ?? from) - from);
  const previous = points.at(-2);
  const before = previous?.[field];
  const distance = (points.at(-1)?.atMs ?? 0) - (previous?.atMs ?? 0);
  const diff =
    distance > 0 && distance < staleMs && last != null && before != null
      ? signed(last - before, field === "cpuPercent" ? (n) => n.toFixed(1) + "%p" : memory)
      : undefined;
  const lines: string[] = [];
  const dots: { x: number; y: number }[] = [];
  let gap = true;
  for (const [i, point] of points.entries()) {
    const value = point[field];
    if (value == null) {
      gap = true;
      continue;
    }
    const x = 3 + (214 * (point.atMs - from)) / span;
    const y = 54 - (48 * value) / Math.max(1, peak ?? 0);
    const pause = point.atMs - (points[i - 1]?.atMs ?? 0) >= staleMs;
    dots.push({ x, y });
    lines.push(`${gap || pause ? "M" : "L"}${x},${y}`);
    gap = false;
  }
  return (
    <section className={s.metric}>
      <div>{title}</div>
      <strong>{format(last)}</strong>
      <svg
        viewBox="0 0 220 58"
        role="img"
        aria-label={`${title} 추이 · 측정 ${values.length}개 · 최대 ${format(peak)}`}
      >
        <path d="M3,54 H217" stroke="var(--border)" fill="none" />
        <path d={lines.join(" ")} fill="none" stroke="currentColor" strokeWidth="2" />
        {dots.map(({ x, y }, i) => (
          <circle key={i} cx={x} cy={y} r="1.7" fill="currentColor" />
        ))}
      </svg>
      <small>
        최대 {format(peak)}
        {diff && ` · 직전 대비 ${diff}`}
      </small>
    </section>
  );
}

function Snapshot({ data, outdated }: { data: TaskResources; outdated: boolean }) {
  const points = data.samples.slice(-60);
  const point = points.at(-1);
  const now = useVisibleClock();
  if (!point) return <p>관측 자료가 없습니다.</p>;
  const stale = outdated || now - point.atMs >= staleMs || point.atMs - now > staleMs;
  const high =
    !stale && point.status === "observed" && ((point.cpuPercent ?? 0) >= 100 || (point.memoryBytes ?? 0) >= 1024 ** 3);
  return (
    <>
      <p>
        {point.status === "inactive" ? "중단됨" : owner[data.attribution]} · {time(point.atMs)} 관측 · 최근{" "}
        {points.length}개
      </p>
      {stale && <p className={s.warning}>오래된 관측입니다. 다시 읽기 전까지 현재 사용량을 알 수 없습니다.</p>}
      {point.status === "inactive" && (
        <p>{stale ? "마지막 관측 당시 실행 중인 대상이 없었습니다." : "지금 실행 중인 대상이 없습니다."}</p>
      )}
      {point.status === "partial" && <p className={s.warning}>일부만 관측했습니다. 실제 사용량은 더 클 수 있습니다.</p>}
      {point.status === "unavailable" && <p>대상이나 측정 정보를 확인할 수 없습니다.</p>}
      {high && <p className={s.warning}>높은 사용량 · CPU 100% 이상 또는 메모리 1 GiB 이상</p>}
      <div className={s.trends}>
        <Trend points={points} field="cpuPercent" />
        <Trend points={points} field="memoryBytes" />
      </div>
      <small>CPU 100%는 논리 CPU 한 개에 해당합니다. 처음 읽거나 실행이 바뀌면 다음 측정까지 기다리세요.</small>
      <div className={s.ports}>
        <strong>WSL TCP 수신 포트</strong>
        {data.ports.map((n) => (
          <code key={n}>{n}</code>
        ))}
        {data.portsComplete && !data.ports.length && <span>{stale ? "마지막 관측 당시 없음" : "없음"}</span>}
      </div>
      {!data.portsComplete && <p>포트 목록 일부 또는 전부를 확인할 수 없습니다.</p>}
      <strong>소속 프로세스 · {point.processCount == null ? "확인 불가" : point.processCount + "개"}</strong>
      {data.limited && <p>프로세스 일부만 표시합니다.</p>}
      {!!data.processes.length && (
        <div className={s.scroll}>
          <table aria-label="소속 프로세스">
            <thead>
              <tr>
                <th>도구</th>
                <th>PID</th>
                <th>시작 시각</th>
                <th>CPU</th>
                <th>메모리</th>
              </tr>
            </thead>
            <tbody>
              {data.processes.map((row) => (
                <tr key={`${row.pid}:${row.startTimeMs}`}>
                  <td>{row.name ?? "기타"}</td>
                  <td>
                    {row.pid}
                    {row.parentPid != null && <small>상위 PID {row.parentPid}</small>}
                  </td>
                  <td>{new Date(row.startTimeMs).toLocaleString("ko-KR")}</td>
                  <td>{percent(row.cpuPercent)}</td>
                  <td>{memory(row.memoryBytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

function Pressure() {
  const { system } = useSystemMetrics("system");
  const info = system.data;
  const now = useVisibleClock();
  if (!info || system.isError)
    return <p>{system.isPending ? "시스템 상태를 읽고 있습니다." : "시스템 상태 측정 불가"}</p>;
  return (
    <section className={s.host}>
      <strong>WSL 전체 · 최근 10초 대기 비율</strong>
      {now - system.dataUpdatedAt >= staleMs && <p>시스템 관측이 오래됐습니다.</p>}
      <p>
        사용 가능한 메모리 {memory(info.memoryAvailableBytes)} / {memory(info.memoryTotalBytes)} · 스왑 사용{" "}
        {memory(info.swapUsedBytes)} / {memory(info.swapTotalBytes)}
      </p>
      <div className={s.ports}>
        <span>CPU {percent(info.cpuPressure?.some?.avg10)}</span>
        <span>메모리 {percent(info.memoryPressure?.full?.avg10)}</span>
        <span>입출력 {percent(info.ioPressure?.full?.avg10)}</span>
      </div>
      <small>CPU는 일부 작업이, 메모리와 입출력은 실행 가능한 작업 모두가 기다린 시간의 비율입니다.</small>
    </section>
  );
}

export function ResourcePanel({ target, label, close }: Target & { close(): void }) {
  const visible = usePageVisible();
  const { state } = useRpcSession();
  const details = useRpcQuery("observe.task_resources", target, {
    enabled: visible,
    refetchOnMount: "always",
    refetchInterval: visible ? pollMs : false,
    refetchIntervalInBackground: true,
    staleTime: 0,
  });
  const paused = !visible || state !== "ready" || details.isFetching;
  return (
    <Dialog
      open
      title="자원 상세"
      width={690}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button
            aria-disabled={paused || undefined}
            onClick={() => {
              if (!paused) void details.refetch({ cancelRefetch: false });
            }}
          >
            사용량 다시 읽기
          </Button>
          <Button aria-label="자원 상세 닫기" onClick={close}>
            닫기
          </Button>
        </>
      }
    >
      <div className={s.content}>
        <strong>
          {kind[target.kind]} · {shown(label)}
        </strong>
        {state !== "ready" ? (
          <p>데몬에 다시 연결한 뒤 확인하세요.</p>
        ) : details.isError ? (
          <p role="alert">작업의 자원 사용량을 읽지 못했습니다.</p>
        ) : (
          details.isPending && <p role="status">사용량을 읽고 있습니다.</p>
        )}
        {details.data && <Snapshot data={details.data} outdated={state !== "ready" || details.isError} />}
        <Pressure />
      </div>
    </Dialog>
  );
}

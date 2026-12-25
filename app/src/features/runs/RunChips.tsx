import type { Run } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { openExternal } from "../../shell/external";
import { useVisibleClock } from "../../shell/visibility";
import { Button, useToasts } from "../../ui";
import s from "./RunsPage.module.css";
import { usePortList } from "./systemMetrics";

function Elapsed({ startedMs, endedMs }: { startedMs: number; endedMs: number | null }) {
  const now = useVisibleClock(endedMs === null ? 1000 : false);
  const elapsed = Math.max(0, Math.floor(((endedMs ?? now) - startedMs) / 1000));
  return (
    <span>
      경과 {Math.floor(elapsed / 60)}분 {elapsed % 60}초
    </span>
  );
}

export function RunChips({ run }: { run: Run }) {
  const ports = usePortList();
  const processes = useRpcQuery(
    "observe.processes",
    { projectId: run.projectId },
    { enabled: !run.windows, refetchInterval: run.windows ? false : 3000 },
  );
  const owned = run.windows ? [] : (processes.data?.filter((process) => process.runId === run.id) ?? []);
  const cpu = owned.reduce((sum, process) => sum + process.cpuPercent, 0);
  const memory = owned.reduce((sum, process) => sum + process.rssBytes, 0);
  const numbers = [
    ...new Set([
      ...(ports.data?.items.filter((port) => port.runId === run.id).map((port) => port.port) ?? []),
      ...(run.windows && run.ready && run.port ? [run.port] : []),
    ]),
  ];
  return (
    <div className={s.chips} aria-label="실행 자원">
      {numbers.map((port) => (
        <Button
          key={port}
          size="sm"
          aria-label={`포트 ${port} 브라우저로 열기`}
          onClick={() =>
            void openExternal(`http://localhost:${port}`).catch(() =>
              useToasts.getState().push({ tone: "danger", title: "브라우저를 열지 못했습니다" }),
            )
          }
        >
          :{port}
        </Button>
      ))}
      {run.windows && <span>Windows 자원 측정 없음</span>}
      <span>CPU {owned.length ? `${cpu.toFixed(1)}%` : "—"}</span>
      <span>메모리 {owned.length ? `${(memory / 1048576).toFixed(1)} MiB` : "—"}</span>
      <Elapsed startedMs={run.startedMs} endedMs={run.endedMs} />
      {(ports.isError || processes.isError) && (
        <Button
          size="sm"
          onClick={() => {
            void ports.refetch();
            void processes.refetch();
          }}
        >
          자원 다시 불러오기
        </Button>
      )}
    </div>
  );
}

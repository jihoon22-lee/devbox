import { Activity, Cpu, Network, RefreshCw, Search, Timer } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ClientState } from "../../rpc/client";
import type { DaemonPerformance } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { pageVisible, usePageVisible } from "../../shell/visibility";
import { Badge, Button } from "../../ui";
import { useOptionalProjectData } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { searchTimings } from "../search/timings";
import s from "./PerformanceSettings.module.css";
import { RunStoragePanel, useStorageSample } from "./RunStoragePanel";
import { useStartupTimings } from "./startupTimings";

const performanceKey = ["system.performance", {}] as const;
const stateNames: Record<ClientState, string> = {
  connecting: "연결 중",
  ready: "연결됨",
  reconnecting: "재연결 중",
  versionMismatch: "버전 불일치",
};
const numbers = new Intl.NumberFormat("ko-KR", { maximumFractionDigits: 2 });
const ms = (value: number | null) => (value === null ? "—" : numbers.format(value) + " ms");

function Resources({
  online,
  loading,
  sample,
  delayed,
}: {
  online: boolean;
  loading: boolean;
  sample?: DaemonPerformance;
  delayed: boolean;
}) {
  if (!online) return <p role="status">연결되면 데몬 자원을 측정합니다.</p>;
  if (delayed) return <p role="alert">측정 시간이 초과되었습니다. [다시 측정]을 눌러 주세요.</p>;
  if (loading) return <p role="status">데몬의 CPU와 메모리를 측정하고 있습니다…</p>;
  if (
    !sample ||
    !Number.isFinite(sample.cpuPercent) ||
    sample.cpuPercent < 0 ||
    !Number.isSafeInteger(sample.rssBytes) ||
    sample.rssBytes <= 0 ||
    !Number.isSafeInteger(sample.sampleMs) ||
    sample.sampleMs <= 0
  )
    return <p role="alert">데몬 자원을 측정하지 못했습니다. [다시 측정]을 눌러 주세요.</p>;
  return (
    <>
      <dl className={s.pair}>
        <div>
          <dt>CPU</dt>
          <dd>{sample.cpuPercent.toFixed(2)}%</dd>
        </div>
        <div>
          <dt>메모리 (RSS)</dt>
          <dd>{(sample.rssBytes / 1048576).toFixed(2)} MiB</dd>
        </div>
      </dl>
      <p>{ms(sample.sampleMs)} 동안의 CPU 평균과 현재 메모리입니다. 한 코어를 모두 쓰면 100%입니다.</p>
    </>
  );
}

function SearchTimes({ rows }: { rows: ReturnType<typeof searchTimings> }) {
  const projects = useOptionalProjectData();
  const current = useCurrentProject((s) => s.id);
  const names = new Map(projects?.data?.items.map((item) => [item.id, item.name]));
  names.set(":all", "모든 프로젝트");
  names.set(":multiple", "여러 프로젝트");
  names.set(":notes", "노트 전체");
  const counts = new Map<string, number>();
  for (const name of names.values()) counts.set(name, (counts.get(name) ?? 0) + 1);
  const label = (id: string) => {
    const name = names.get(id);
    if (id.startsWith(":") || (name && counts.get(name) === 1)) return name;
    const short = id.slice(0, 8);
    const duplicate = rows.some((row) => row.id !== id && row.id.startsWith(short));
    return `${name ?? "프로젝트 이름 없음"} · ${duplicate ? id : short}`;
  };
  return (
    <section className={s.wide} aria-label="검색 시간">
      <h4>
        <Search size={16} aria-hidden="true" />
        검색 시간
      </h4>
      {rows.length ? (
        <>
          <div className={s.scroll}>
            <table aria-label="범위별 검색 시간">
              <thead>
                <tr>
                  <th scope="col">검색 범위</th>
                  <th scope="col">표본</th>
                  <th scope="col">최근</th>
                  <th scope="col">중앙값</th>
                  <th scope="col">p95</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.id}>
                    <th scope="row">
                      {label(row.id)} {current === row.id && <Badge tone="info">현재</Badge>}
                    </th>
                    <td>{row.samples}건</td>
                    <td>{ms(row.lastMs)}</td>
                    <td>{ms(row.p50Ms)}</td>
                    <td>{ms(row.p95Ms)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p>
            통합 검색과 빠른 열기에서 마지막 결과를 읽을 때까지 잽니다. 노트를 함께 검색하면 전체 노트 검색 시간도
            포함됩니다.
          </p>
        </>
      ) : (
        <p>완료된 검색이 없습니다. 통합 검색이나 빠른 열기를 사용한 뒤 확인하세요.</p>
      )}
    </section>
  );
}

function Startup({ firstReady, native }: { firstReady: number | null; native: ReturnType<typeof useStartupTimings> }) {
  const { main, timings } = native;
  const data = timings.data;
  const longest = Math.max(1, ...(data?.rows.map((row) => row.ms) ?? []));
  return (
    <section className={s.wide} aria-label="앱 시작">
      <h4>
        <Timer size={16} aria-hidden="true" />앱 시작
      </h4>
      <div className={s.line}>
        <span>이 창 연결 준비</span>
        <strong>{ms(firstReady)}</strong>
      </div>
      <p>이 창에서 화면 로드를 시작한 뒤 처음 요청할 수 있을 때까지 걸린 시간입니다.</p>
      {!main ? (
        <p>앱 시작 단계별 시간은 Windows 앱의 주 창에서 확인할 수 있습니다.</p>
      ) : timings.isError ? (
        <p role="alert">앱 시작 기록을 읽지 못했습니다. [다시 측정]을 눌러 주세요.</p>
      ) : data?.rows.length ? (
        <>
          <h5>Windows 앱 시작부터 단계 완료까지 · 시도 {data.attempts}회</h5>
          <dl className={s.phases}>
            {data.rows.map(({ label, ms: elapsed }) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>
                  <span className={s.track} aria-hidden="true">
                    <span style={{ width: (elapsed / longest) * 100 + "%" }} />
                  </span>
                  <span>{ms(elapsed)}</span>
                </dd>
              </div>
            ))}
          </dl>
          <p>
            프로세스 시작부터 잰 누적 시간입니다. systemd와 사용자 서비스 관리자, 환경 설정과 점검은 각 쌍을 같은 명령이
            끝날 때 함께 기록합니다. 에이전트 목록은 처음 열었을 때 기록됩니다.
          </p>
        </>
      ) : (
        <p>아직 기록된 시작 단계가 없습니다.</p>
      )}
    </section>
  );
}

export function PerformanceSettings() {
  const { client, state, qc } = useRpcSession();
  const visible = usePageVisible();
  const daemon = useRpcQuery(...performanceKey, { enabled: visible, staleTime: 0, refetchOnWindowFocus: false });
  const native = useStartupTimings(visible);
  const storage = useStorageSample(visible);
  const manual = useRef<Promise<unknown>>(undefined);
  useLayoutEffect(() => {
    if (!visible) void qc.cancelQueries({ queryKey: performanceKey, exact: true });
    return () => {
      manual.current = undefined;
    };
  }, [qc, visible]);
  const [delayed, setDelayed] = useState(false);
  useEffect(() => {
    if (!visible || !daemon.isFetching || state !== "ready") return;
    setDelayed(false);
    const timer = window.setTimeout(() => {
      if (qc.getQueryState(performanceKey)?.fetchStatus === "fetching") {
        setDelayed(true);
        void qc.cancelQueries({ queryKey: performanceKey, exact: true });
      }
    }, 5000);
    return () => window.clearTimeout(timer);
  }, [visible, daemon.isFetching, state, qc]);
  const [requested, setRequested] = useState(Date.now);
  const at = Math.max(requested, daemon.dataUpdatedAt, daemon.errorUpdatedAt);
  const snapshot = useMemo(
    () => ({
      at,
      state,
      ...client.diagnostics(),
      searches: searchTimings(client),
    }),
    [client, at, state],
  );
  const { rpc, connection, subscriptions } = snapshot;
  const online = snapshot.state === "ready";
  const refresh = () => {
    setRequested(Date.now());
    if (online && visible && !manual.current) {
      // Scanning history consumes daemon CPU. Wait for this sample, including a failed or timed-out read.
      const welcome = client.welcomeCount;
      const request = daemon.refetch();
      manual.current = request;
      void request.then(() => {
        if (manual.current !== request) return;
        manual.current = undefined;
        if (client.state === "ready" && client.welcomeCount === welcome && pageVisible()) storage.measure();
      });
    }
    if (native.main && visible) void native.timings.refetch();
  };
  return (
    <div className={s.page}>
      <header>
        <h3>성능 진단</h3>
        <Badge tone={online ? "ok" : "warn"}>{stateNames[state]}</Badge>
        <span className={s.time}>{new Date(snapshot.at).toLocaleTimeString("ko-KR")} 기준</span>
        <Button onClick={refresh} disabled={daemon.isFetching || storage.sample.loading}>
          <RefreshCw size={14} aria-hidden="true" />
          다시 측정
        </Button>
      </header>
      <p>이 창의 통계는 메모리에만 보관합니다. 명령·문서 내용·검색어는 기록하지 않습니다.</p>
      <div className={s.grid}>
        <section aria-label="데몬 자원">
          <h4>
            <Cpu size={16} aria-hidden="true" />
            데몬 자원
          </h4>
          <Resources
            online={online}
            delayed={delayed}
            loading={daemon.isFetching || daemon.isPending}
            sample={daemon.isError ? undefined : daemon.data}
          />
        </section>
        <section aria-label="RPC 응답">
          <h4>
            <Activity size={16} aria-hidden="true" />
            RPC 응답
          </h4>
          <dl className={s.pair}>
            <div>
              <dt>중앙값 (p50)</dt>
              <dd>{ms(rpc.p50Ms)}</dd>
            </div>
            <div>
              <dt>p95</dt>
              <dd>{ms(rpc.p95Ms)}</dd>
            </div>
          </dl>
          <div className={s.facts}>
            <span>성공 {rpc.succeeded}건</span>
            <span>실패 {rpc.failed}건</span>
            <span>취소 {rpc.cancelled}건</span>
          </div>
          <p>최근 성공 {rpc.samples}건 기준입니다. 데몬 자원과 실행 기록 용량 측정은 제외합니다.</p>
        </section>
        <section className={s.wide} aria-label="연결과 구독">
          <h4>
            <Network size={16} aria-hidden="true" />
            연결과 구독
          </h4>
          <div className={s.line}>
            <strong>연결</strong>
            <div className={s.facts}>
              <span>끊김 {connection.disconnects}회</span>
              <span>복구 {connection.reconnects}회</span>
              <span>직전 복구 {ms(connection.lastRecoveryMs)}</span>
            </div>
          </div>
          <div className={s.line}>
            <strong>이벤트 구독 {subscriptions.requested}개</strong>
            <div className={s.facts}>
              <span>활성 {subscriptions.active}개</span>
              <span>대기 {subscriptions.waiting}개</span>
              <span>거절 {subscriptions.rejected}개</span>
            </div>
          </div>
          <p>
            복구 시간은 연결이 끊겼다가 다시 요청할 수 있을 때까지입니다. 일부 구독은 이후에도 재시도할 수 있습니다.
          </p>
        </section>
        <SearchTimes rows={snapshot.searches} />
        <RunStoragePanel sample={storage.sample} />
        <Startup firstReady={connection.firstReadyMs} native={native} />
      </div>
      <p>응답과 검색은 최근 성공한 최대 256건씩 집계합니다. p95는 이 시간 안에 95% 이상의 요청이 끝났다는 뜻입니다.</p>
    </div>
  );
}

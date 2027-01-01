import { useEffect, useRef, useState } from "react";
import type { PortBinding, PortResolution, TerminationStatus } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
import { Button } from "../../ui";
import { shown } from "../agents/chat/unseen";
import type { ProcessTarget } from "./ProcessTermination";
import s from "./TerminationReceipt.module.css";

export interface Receipt extends ProcessTarget {
  key: number;
  ports: number[] | null;
  bindings?: PortBinding[];
}

export function listenerText({ addr, port }: NonNullable<ProcessTarget["listener"]>) {
  const address = shown(addr);
  return `WSL TCP ${address.includes(":") ? `[${address}]` : address}:${port}`;
}

const AUTO_READS = 5;
const INTERVAL_MS = 1000;
const TIMEOUT_MS = 5000;

const processLabel: Record<TerminationStatus["process"], string> = {
  alive: "아직 실행 중",
  exited: "프로세스 종료 확인",
  replaced: "PID 재사용 · 시작 시각이 다른 프로세스입니다",
  unknown: "프로세스 확인 불가",
};
const portLabel: Record<PortResolution["state"], string> = {
  listening: "계속 사용 중",
  released: "해제 확인",
  reused: "재점유",
  unknown: "확인 불가",
};

/** A missing row says nothing about a particular listener. Preserve every original port. */
function resolution(ports: Receipt["ports"], status: TerminationStatus) {
  const found = new Map((status.ports ?? []).map((row) => [row.port, row]));
  return ports?.map((port) => found.get(port) ?? { port, state: "unknown" as const, pid: null }) ?? null;
}

interface Reading {
  session: number;
  pending: boolean;
  failed?: boolean;
  result?: TerminationStatus;
  stopped?: boolean;
}

/** One read at a time, scoped to this acceptance, with no write path in retries. */
function useObservation(receipt: Receipt) {
  const { client, state, generation } = useRpcSession();
  const visible = usePageVisible();
  const ready = state === "ready" && visible;
  const left = useRef(AUTO_READS);
  const [manual, setManual] = useState(0);
  const [reading, setReading] = useState<Reading | undefined>(() => ({ session: client.welcomeCount, pending: true }));
  useEffect(() => {
    void generation;
    if (!ready) {
      setReading((old) => (state === "ready" && old?.result ? { ...old, pending: false } : undefined));
      return;
    }
    if (!left.current) return;
    const session = client.welcomeCount;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const current = () => !signal.aborted && client.state === "ready" && client.welcomeCount === session;
    const unavailable = () => {
      if (!current()) return;
      left.current = 0;
      setReading({ session, pending: false, failed: true });
      controller.abort();
    };
    const read = async () => {
      if (!current()) return;
      left.current--;
      setReading((before) => ({
        session,
        pending: true,
        result: !manual && before?.session === session ? before.result : undefined,
      }));
      timer = setTimeout(unavailable, TIMEOUT_MS);
      const { pid, startTimeMs, ports, bindings } = receipt;
      try {
        // Socket identities may exceed Number.MAX_SAFE_INTEGER. Keep the exact values from the receipt.
        const result = await client.call(
          "observe.termination_status",
          { pid, startTimeMs, ports, ...(bindings && { bindings }) },
          { signal },
        );
        if (!current()) return;
        clearTimeout(timer);
        const rows = resolution(ports, result);
        const finished =
          (result.process === "exited" || result.process === "replaced") &&
          (!rows || rows.every(({ state }) => state === "released" || state === "reused"));
        if (finished) left.current = 0;
        setReading({ session, pending: false, result, stopped: !manual && !finished && left.current === 0 });
        if (left.current) timer = setTimeout(() => void read(), INTERVAL_MS);
      } catch {
        clearTimeout(timer);
        unavailable();
      }
    };
    if (manual) void read();
    else queueMicrotask(() => void read());
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [client, generation, manual, ready, receipt, state]);
  const current = ready && reading?.session === client.welcomeCount ? reading : undefined;
  const refresh = () => {
    if (!ready || current?.pending) return;
    left.current = 1;
    setManual((n) => n + 1);
  };
  return { current, ready, refresh };
}

function PortResults({ receipt, result }: { receipt: Receipt; result: TerminationStatus }) {
  const rows = resolution(receipt.ports, result);
  if (!rows) return <span>요청 전 포트 확인 불가</span>;
  if (!rows.length) return <span>요청 전 열린 TCP 포트 없음</span>;
  const list = (
    <ul className={s.ports} aria-label="요청 전 열려 있던 WSL TCP 포트">
      {rows.map(({ port, state, pid }) => (
        <li key={port}>
          {port} · {portLabel[state]}
          {(state === "listening" || state === "reused") && pid != null ? ` · PID ${pid}` : ""}
        </li>
      ))}
    </ul>
  );
  if (rows.length <= 8)
    return (
      <>
        <span>WSL TCP</span>
        {list}
      </>
    );
  const count = (state: PortResolution["state"]) => rows.filter((row) => row.state === state).length;
  return (
    <details>
      <summary>
        WSL TCP 포트 {rows.length}개 · 해제 {count("released")}개 · 재점유 {count("reused")}개 · 계속 사용 중{" "}
        {count("listening")}개 · 확인 불가 {count("unknown")}개
      </summary>
      {list}
    </details>
  );
}

export function TerminationReceipt({ receipt, dismiss }: { receipt: Receipt; dismiss(): void }) {
  const { current, ready, refresh } = useObservation(receipt);
  const { pid, startTimeMs, name, listener } = receipt;
  const result = current?.result;
  return (
    <section className={s.receipt} aria-label={`PID ${pid} 종료 상태 · 시작 ${startTimeMs}ms`}>
      <div className={s.line}>
        <strong>종료 요청 접수 · PID {pid}</strong>
        <span>
          시작 {new Date(startTimeMs).toLocaleString("ko-KR")} ({startTimeMs}ms)
        </span>
        {listener && <bdi>{listenerText(listener)}</bdi>}
        <bdi>{shown(name)}</bdi>
      </div>
      <div role="status" aria-atomic="true" aria-busy={current?.pending}>
        {!ready ? (
          "연결 후 다시 확인"
        ) : current?.failed ? (
          "종료 상태를 확인하지 못했습니다."
        ) : result ? (
          <div className={s.line}>
            <span>{processLabel[result.process]}</span>
            <PortResults receipt={receipt} result={result} />
            {current?.stopped && <span>자동 확인을 마쳤습니다.</span>}
          </div>
        ) : current?.pending ? (
          "종료 상태를 확인하는 중…"
        ) : (
          "상태를 다시 확인하세요."
        )}
      </div>
      <div className={s.line}>
        {result && <span>관측 {new Date(result.observedMs).toLocaleString("ko-KR")}</span>}
        <Button size="sm" disabled={!ready} aria-disabled={current?.pending || undefined} onClick={refresh}>
          상태 다시 확인
        </Button>
        <Button
          size="sm"
          onClick={(event) => {
            event.currentTarget
              .closest("section")
              ?.parentElement?.closest<HTMLElement>("section[tabindex]")
              ?.focus({ preventScroll: true });
            dismiss();
          }}
        >
          표시 닫기
        </Button>
      </div>
    </section>
  );
}

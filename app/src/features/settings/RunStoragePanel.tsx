import { HardDrive } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { RunStorage } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import s from "./PerformanceSettings.module.css";

type Reading = RunStorage & { generation: number; order: number; at: number };
type Sample = {
  current?: Reading;
  change?: Pick<RunStorage, "rows" | "recordBytes" | "logBytes">;
  loading?: boolean;
  failed?: boolean;
};

// One complete baseline per client, independent of the lifetime of a settings tab.
// A daemon reset invalidates even requests still waiting for a reply.
type History = { issued: number; last?: Reading };
const history = new WeakMap<RpcClient, History>();
function measurements(client: RpcClient) {
  const known = history.get(client);
  if (known) return known;
  const entry: History = { issued: 0 };
  history.set(client, entry);
  const forget = client.onReset(() => {
    history.delete(client);
    forget();
  });
  return entry;
}

function latest(client: RpcClient, generation: number) {
  const last = history.get(client)?.last;
  return last?.generation === generation ? last : undefined;
}

const valid = (value?: RunStorage): value is RunStorage =>
  !!value &&
  typeof value.partial === "boolean" &&
  [value.logBytes, value.recordBytes, value.logFiles, value.rows].every((n) => Number.isSafeInteger(n) && n >= 0);

/** Do not sample on startup or focus. Logs can grow without a new database revision. */
export function useStorageSample(visible: boolean) {
  const { client, state, generation } = useRpcSession();
  const [sample, set] = useState<Sample>({});
  const pending = useRef<AbortController>(undefined);
  useLayoutEffect(() => {
    set({ current: state === "ready" ? latest(client, generation) : undefined });
    return () => {
      pending.current?.abort();
      pending.current = undefined;
    };
  }, [client, state, generation]);
  useEffect(() => {
    if (visible || !pending.current) return;
    pending.current.abort();
    pending.current = undefined;
    // Cancelling a scan must keep the displayed result, including a partial reading.
    set(({ current, change }) => ({ current, change }));
  }, [visible]);

  function measure() {
    if (!visible || state !== "ready" || pending.current) return;
    const controller = new AbortController();
    const entry = measurements(client);
    const order = ++entry.issued;
    pending.current = controller;
    set(({ current, change }) => ({ current, change, loading: true }));
    const finish = (value?: RunStorage) => {
      if (pending.current !== controller) return;
      pending.current = undefined;
      clearTimeout(timer);
      if (history.get(client) !== entry || client.state !== "ready") return set({});
      const before = latest(client, generation);
      if (before && before.order > order) return set({ current: before });
      if (!valid(value)) return set(({ current, change }) => ({ current, change, failed: true }));
      const { rows, recordBytes, logFiles, logBytes, partial } = value;
      const current = { rows, recordBytes, logFiles, logBytes, partial, order, generation, at: Date.now() };
      const change =
        !partial && before
          ? {
              rows: rows - before.rows,
              recordBytes: recordBytes - before.recordBytes,
              logBytes: logBytes - before.logBytes,
            }
          : undefined;
      if (!partial) entry.last = current;
      set({ current, change });
    };
    const timer = window.setTimeout(() => {
      finish();
      controller.abort();
    }, 5000);
    controller.signal.addEventListener("abort", () => clearTimeout(timer), { once: true });
    void client.call("runtime.summary", { storage: true }, { signal: controller.signal }).then(
      (result) => finish(result?.storage),
      () => finish(),
    );
  }
  return { sample, measure };
}

function size(bytes: number) {
  if (Math.abs(bytes) < 1024) return bytes + " B";
  if (Math.abs(bytes) < 1048576) return (bytes / 1024).toFixed(2) + " KiB";
  return (bytes / 1048576).toFixed(2) + " MiB";
}
const delta = (n: number, unit: (value: number) => string) => (n > 0 ? "+" : "") + unit(n);

export function RunStoragePanel({ sample }: { sample: Sample }) {
  const { current, change } = sample;
  return (
    <section className={s.wide} aria-label="실행 이력과 로그">
      <h4>
        <HardDrive size={16} aria-hidden="true" />
        실행 이력과 로그
      </h4>
      {sample.failed && <p role="alert">실행 이력과 로그 크기를 확인하지 못했습니다. [다시 측정]을 눌러 주세요.</p>}
      {sample.loading && <p role="status">실행 기록과 로그 파일 크기를 확인하고 있습니다…</p>}
      {current && (
        <>
          <p>
            {sample.loading || sample.failed ? "이전 측정" : "용량 측정 완료"}{" "}
            <time dateTime={new Date(current.at).toISOString()}>{new Date(current.at).toLocaleString("ko-KR")}</time>
          </p>
          <div className={s.line}>
            <strong>실행 기록 {current.rows.toLocaleString("ko-KR")}건</strong>
            <span>본문 {size(current.recordBytes)}</span>
          </div>
          <div className={s.line}>
            <strong>로그 {current.logFiles.toLocaleString("ko-KR")}개</strong>
            <span>{size(current.logBytes)}</span>
          </div>
          {current.partial && (
            <p role="status">일부 로그만 확인해 실제 크기는 더 클 수 있습니다. [다시 측정]으로 확인하세요.</p>
          )}
          {change && (
            <p>
              직전 전체 측정 대비 실행 기록 {delta(change.rows, (n) => n + "건")}, 본문{" "}
              {delta(change.recordBytes, size)}, 로그 {delta(change.logBytes, size)}
            </p>
          )}
          <p>
            모든 프로젝트와 개인 실행을 합산합니다. 기록 본문은 DB의 색인과 여유 공간을 제외합니다. 로그는 기록을 측정한
            뒤 파일 크기만 합산하므로 실행 중에는 두 집계의 시점이 다를 수 있습니다.
          </p>
        </>
      )}
      {!current && !sample.loading && !sample.failed && (
        <p>[다시 측정]을 누르면 기록과 로그 크기를 확인합니다. 두 번 측정하면 변화량도 볼 수 있습니다.</p>
      )}
    </section>
  );
}

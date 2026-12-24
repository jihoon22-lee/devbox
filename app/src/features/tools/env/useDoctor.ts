import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { create } from "zustand";
import { RpcError } from "../../../rpc/client";
import type { DoctorReport } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";

type Busy = "all" | "refresh" | ReadonlySet<string> | null;
/** `at`: when the answer that stayed on the screen was read. A newer one ends the failure. */
type Failed = { error: RpcError; at: number | undefined };
const KEY = ["system.doctor", {}] as const;

/** One for every place that shows the check, so that all of them say the same. */
const useChecking = create<{ busy: Busy; failed: Failed | null; notice: string }>(() => ({
  busy: null,
  failed: null,
  notice: "",
}));
let screens = 0;

/** A check that a restart or a lost connection ended is not a failed one: it runs again when connected. */
const failure = (error: unknown): RpcError | null => {
  const known = error instanceof RpcError ? error : new RpcError("internal");
  return known.code === "daemon_restarting" || known.code === "connection_lost" ? null : known;
};

/** What the last [셸 환경 다시 읽기] said. */
export const useRefreshNotice = () => useChecking((state) => state.notice);

export function useDoctor(): {
  report?: DoctorReport;
  readMs?: number;
  error: RpcError | null;
  busy: Busy;
  recheck(ids?: string[]): Promise<boolean>;
  refresh(): Promise<void>;
} {
  const client = useRpc();
  const qc = useQueryClient();
  const query = useRpcQuery("system.doctor", {});
  const reread = useRpcMutation("system.refresh_env");
  const { busy, failed } = useChecking();
  useEffect(() => {
    screens += 1;
    return () => {
      screens -= 1;
      // What was said about an earlier visit is not said again on the next one.
      if (!screens) useChecking.setState({ failed: null, notice: "" });
    };
  }, []);

  const run = async (ids?: string[]) => {
    const before = useChecking.getState().busy;
    const others = before instanceof Set ? [...before] : [];
    useChecking.setState({ busy: ids ? new Set([...others, ...ids]) : "all", failed: null });
    try {
      const report = await client.call("system.doctor", ids ? { only: ids } : {});
      if (!ids) qc.setQueryData<DoctorReport>(KEY, report);
      else
        qc.setQueryData<DoctorReport>(
          KEY,
          (old) => old && merge(old, ids, report),
          // The other rows are as old as they were.
          { updatedAt: qc.getQueryState(KEY)?.dataUpdatedAt },
        );
      return true;
    } catch (cause) {
      const error = failure(cause);
      if (error) useChecking.setState({ failed: { error, at: qc.getQueryState(KEY)?.dataUpdatedAt } });
      return false;
    } finally {
      const now = useChecking.getState().busy;
      const left = ids && now instanceof Set ? [...now].filter((id) => !ids.includes(id)) : [];
      useChecking.setState({ busy: left.length ? new Set(left) : null });
    }
  };

  return {
    report: query.data,
    readMs: query.dataUpdatedAt || undefined,
    error: failed && failed.at === query.dataUpdatedAt ? failed.error : query.error ? failure(query.error) : null,
    busy,
    async recheck(ids) {
      const now = useChecking.getState().busy;
      if (now && (typeof now === "string" || !ids || ids.some((id) => now.has(id)))) return false;
      return run(ids);
    },
    async refresh() {
      if (useChecking.getState().busy) return;
      useChecking.setState({ busy: "refresh", notice: "" });
      try {
        const result = await reread.mutateAsync({});
        useChecking.setState({
          notice: result.restarting
            ? "데몬을 다시 시작합니다. 다시 연결되면 환경을 확인합니다."
            : "셸 환경 파일을 다시 읽었습니다. 현재 데몬에는 다음 시작부터 적용됩니다.",
        });
        if (!result.restarting) await run();
      } catch {
        useChecking.setState({ notice: "셸 환경을 다시 읽지 못했습니다" });
      } finally {
        if (useChecking.getState().busy === "refresh") useChecking.setState({ busy: null });
      }
    },
  };
}

/** Puts the answered rows in place; a row that was asked for and is not answered is gone. */
function merge(old: DoctorReport, ids: string[], report: DoctorReport): DoctorReport {
  const fresh = new Map(report.checks.map((check) => [check.id, check]));
  const kept = old.checks.flatMap((check) => (ids.includes(check.id) ? (fresh.get(check.id) ?? []) : [check]));
  const known = new Set(old.checks.map((check) => check.id));
  return { ...old, checks: [...kept, ...report.checks.filter((check) => !known.has(check.id))] };
}

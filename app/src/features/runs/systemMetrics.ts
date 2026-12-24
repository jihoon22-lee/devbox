import { type UseQueryResult, useQueryClient } from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useState } from "react";
import { create } from "zustand";
import type { RpcError } from "../../rpc/client";
import type { ContainerFreshness, PortList, SystemInfo } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";

const INTERVAL_MS = 3000;

export function useSystemMetrics(view: "system" | "ports" | "processes" | "units" | "all" = "all") {
  const visible = usePageVisible();
  const system = useRpcQuery(
    "observe.system",
    {},
    {
      enabled: visible && (view === "system" || view === "all"),
      refetchInterval: visible ? INTERVAL_MS : false,
      refetchIntervalInBackground: true,
      staleTime: 0,
    },
  );
  return { system };
}

/** How many places of this window show the port list itself. */
const useFreshness = create<{ count: number }>(() => ({ count: 0 }));

/** While `on`, every `usePortList` of this window reads the containers at once. Only the port list calls this. */
export function useFreshPorts(on: boolean): void {
  // Before the queries subscribe: none of them then asks for the old kind first.
  useLayoutEffect(() => {
    if (!on) return;
    useFreshness.setState(({ count }) => ({ count: count + 1 }));
    return () => useFreshness.setState(({ count }) => ({ count: count - 1 }));
  }, [on]);
}

/**
 * The listening ports, read every 3 seconds. A read walks every process's open files, so all callers
 * of a window share one query: the fresh one while the port list shows, the recent one otherwise.
 */
export function usePortList(
  enabled = true,
): Pick<UseQueryResult<PortList, RpcError>, "data" | "isError" | "error" | "isPending" | "refetch"> {
  const visible = usePageVisible();
  const fresh = useFreshness(({ count }) => count > 0);
  // Not in the first commit: a port list mounting beside this caller has not yet said what it shows.
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  const read = (containers: ContainerFreshness) => ({
    enabled: mounted && visible && enabled && fresh === (containers === "now"),
    refetchInterval: visible ? INTERVAL_MS : (false as const),
    // A window the user sees but has not focused reads too.
    refetchIntervalInBackground: true,
    // A caller that joins between two reads takes the last answer instead of reading once more.
    staleTime: INTERVAL_MS - 500,
  });
  // Marked stale while hidden: shown again, the list is read at once, however short the time.
  const qc = useQueryClient();
  useEffect(() => {
    if (!visible) void qc.invalidateQueries({ queryKey: ["observe.port_list"], refetchType: "none" });
  }, [visible, qc]);
  const recent = useRpcQuery("observe.port_list", { containers: "recent" }, read("recent"));
  const now = useRpcQuery("observe.port_list", { containers: "now" }, read("now"));
  const [active, other] = fresh ? [now, recent] : [recent, now];
  // While one takes over from the other, what arrived last is shown.
  const data = (other.dataUpdatedAt > active.dataUpdatedAt ? other : active).data;
  const isError = active.isError && active.errorUpdatedAt >= other.dataUpdatedAt;
  return {
    data,
    isError,
    error: isError ? active.error : null,
    isPending: !data && !isError,
    refetch: active.refetch,
  } as Pick<UseQueryResult<PortList, RpcError>, "data" | "isError" | "error" | "isPending" | "refetch">;
}
export function gigabytes(bytes: number) {
  return Number((bytes / 1024 ** 3).toFixed(1));
}
export function memoryLabel(info: SystemInfo) {
  return `${gigabytes(Math.max(0, info.memoryTotalBytes - info.memoryAvailableBytes))}/${gigabytes(info.memoryTotalBytes)}GB`;
}

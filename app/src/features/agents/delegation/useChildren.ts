import { type QueryClient, useQuery } from "@tanstack/react-query";
import { useEffect, useMemo } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { AgentChildren, TimelineItem } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";

import { titleFor } from "./childText";

const method = "agents.children";
type Watch = { count: number; stop(): void };
const windows = new WeakMap<QueryClient, Map<string, Watch>>();

/** A strip, its stop actions and any visible tool rows share one listener and one pending read. */
function watch(client: RpcClient, qc: QueryClient, id: string) {
  const queryKey = [method, { id }];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const discovered = new Set<string>();
  let dirty = false;
  const changed = (seen = true) => {
    dirty ||= seen;
    if (timer !== undefined) return;
    timer = setTimeout(() => {
      timer = undefined;
      // The change may have come after the daemon produced the answer still on its way.
      if (qc.isFetching({ queryKey })) return changed(false);
      const current = qc.getQueryData<AgentChildren>(queryKey);
      const refresh = dirty || current?.children.some((c) => c.task && discovered.has(c.task));
      discovered.clear();
      dirty = false;
      if (refresh) void qc.invalidateQueries({ queryKey });
    }, 250);
  };
  const off = client.subscribe(
    "agents.changed",
    (_, event) => {
      const current = qc.getQueryData<AgentChildren>(queryKey);
      if (event.id === id || current?.children.some((child) => child.task === event.id)) changed();
      else if (qc.isFetching({ queryKey })) {
        discovered.add(event.id);
        changed(false);
      }
    },
    changed,
  );
  return () => {
    off();
    clearTimeout(timer);
    void qc.invalidateQueries({ queryKey, refetchType: "none" });
  };
}

function useWatch(task: string, delegates: boolean) {
  const { client, qc } = useRpcSession();
  useEffect(() => {
    if (!delegates) return;
    const watches = windows.get(qc) ?? new Map<string, Watch>();
    windows.set(qc, watches);
    const current = watches.get(task) ?? { count: 0, stop: watch(client, qc, task) };
    watches.set(task, current);
    current.count++;
    return () => {
      if (--current.count === 0) {
        current.stop();
        watches.delete(task);
      }
    };
  }, [client, qc, task, delegates]);
}

export function useChildrenQuery(task: string, delegates: boolean) {
  useWatch(task, delegates);
  return useRpcQuery(method, { id: task }, { enabled: delegates });
}
export function useChildren(task: string, delegates: boolean): AgentChildren | undefined {
  const { data } = useChildrenQuery(task, delegates);
  return delegates ? data : undefined;
}

/** Observe only the label of this call. No title updates on new receipts, refusals or elapsed time. */
export function useChildTitle(item: TimelineItem, id: string, delegates: boolean) {
  const { client, state } = useRpcSession();
  const start = item.body.kind === "tool" && item.body.name === "start_child";
  const pairs = useRpcQuery("agents.delegation", { id }, { enabled: delegates && start }).data?.pairs;
  const resolve = useMemo(() => titleFor(item), [item]);
  const select = useMemo(() => (data: AgentChildren) => resolve(data, pairs), [resolve, pairs]);
  useWatch(id, delegates);
  const { data } = useQuery({
    queryKey: [method, { id }],
    enabled: delegates && state === "ready",
    networkMode: "always",
    queryFn: ({ signal }) => client.call(method, { id }, { signal }),
    select,
  });
  return data ?? resolve(undefined, pairs);
}

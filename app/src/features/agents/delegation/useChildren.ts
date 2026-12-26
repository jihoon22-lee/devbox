import type { QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { AgentChildren } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";

const method = "agents.children";
type Watch = { count: number; stop(): void };
const windows = new WeakMap<QueryClient, Map<string, Watch>>();

/** A strip, its stop actions and any visible tool rows share one listener and one pending read. */
function watch(client: RpcClient, qc: QueryClient, id: string) {
  const queryKey = [method, { id }];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const changed = () => {
    if (timer !== undefined) return;
    timer = setTimeout(() => {
      timer = undefined;
      // The change may have come after the daemon produced the answer still on its way.
      if (qc.isFetching({ queryKey })) changed();
      else void qc.invalidateQueries({ queryKey });
    }, 250);
  };
  const off = client.subscribe(
    "agents.changed",
    (_, event) => {
      const current = qc.getQueryData<AgentChildren>(queryKey);
      if (event.id === id || current?.children.some((child) => child.task === event.id)) changed();
    },
    changed,
  );
  return () => {
    off();
    clearTimeout(timer);
    void qc.invalidateQueries({ queryKey, refetchType: "none" });
  };
}

export function useChildren(task: string, delegates: boolean): AgentChildren | undefined {
  const { client, qc } = useRpcSession();
  const { data } = useRpcQuery(method, { id: task }, { enabled: delegates });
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
  return delegates ? data : undefined;
}

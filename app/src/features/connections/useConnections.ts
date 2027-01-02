import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { Methods } from "../../rpc/gen/rpc";
import { mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcSession } from "../../rpc/RpcProvider";
import { beginEditorOperation } from "../../shell/editorQuit";
import { composing } from "../../workbench/input";
import { problem } from "./model";

type Local = "connections.list" | "connections.history" | "connections.task";
export function useLocal<M extends Local>(method: M, params: Methods[M]["params"], active = true) {
  const { client, state, generation } = useRpcSession();
  // Do not keep old masked responses when a dialog closes. Two reads may have
  // equal domain revisions and still differ because a new secret was registered.
  return useQuery<Methods[M]["result"]>({
    queryKey: [method, params],
    enabled: active && state === "ready",
    queryFn: ({ signal }) => client.call(method, params, { signal }),
    networkMode: "always",
    retry: false,
    refetchOnMount: "always",
    refetchOnWindowFocus: "always",
    gcTime: 0,
    meta: { generation },
  });
}
export const options = (client: RpcClient) => mutationOptions(client, newAttempt(client), false);

export function useAction() {
  const { client, qc, state, restoring } = useRpcSession();
  const [busy, setBusy] = useState(false);
  const [error, say] = useState("");
  const mounted = useRef(false);
  const lock = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const online = state === "ready" && !restoring;
  function refresh() {
    for (const key of ["connections.list", "connections.history", "connections.task"])
      void qc.invalidateQueries({ queryKey: [key] });
  }
  async function act<T>(request: () => Promise<T>, receive: (data: T) => void, uncertain?: () => void) {
    if (lock.current || !online || composing() || client.state !== "ready" || !mounted.current) return false;
    const release = beginEditorOperation();
    if (!release) return false;
    const welcome = client.welcomeCount;
    lock.current = true;
    setBusy(true);
    say("");
    try {
      const data = await request();
      if (!mounted.current) return false;
      if (client.state !== "ready" || welcome !== client.welcomeCount) {
        uncertain?.();
        say("연결이 바뀌었습니다. 같은 요청을 다시 보내지 않고 기록을 확인합니다.");
        refresh();
        return false;
      }
      receive(data);
      return true;
    } catch (e) {
      if (mounted.current) {
        if (resultUncertain(e)) {
          uncertain?.();
          say("결과 확인 필요 · 같은 요청을 다시 보내지 않았습니다. 기록을 확인하세요.");
        } else say(problem(e));
        refresh();
      }
      return false;
    } finally {
      release();
      lock.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  return { client, act, busy, refresh, online, error, say, locked: () => lock.current };
}
export type Action = ReturnType<typeof useAction>;

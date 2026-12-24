/**
 * gRPC 호출 기록(화면 메모리, 최근 50개). 호출마다 요청 번호·메서드·스트림을 묶어 두어 다른 메서드를 고른 뒤
 * 도착한 응답도 그 호출에 붙고, [취소]는 그 호출의 스트림만 닫는다(AR-F08). 화면을 떠나면 모두 닫고
 * 기다리던 호출은 "취소"로 남긴다.
 */
import { useEffect, useRef } from "react";
import type { GrpcCall } from "../../../../rpc/gen/rpc";
import { useKept, useKeptRef } from "../../../../workbench/kept";
import { SendFailure, useApiBackend } from "../backend";
import { useAlive } from "../useAlive";
import { applyGrpc, type CallRecord, newCall } from "./grpcDrafts";

const MAX_CALLS = 50;

export function useGrpcCalls() {
  const backend = useApiBackend();
  const [calls, setCalls] = useKept<CallRecord[]>("grpc.calls", []);
  const [left, setLeft] = useKept("grpc.left", false);
  const alive = useAlive();
  const streams = useRef(new Map<number, { close(): void }>());
  // Kept: a number counted again would name a call that is still listed.
  const next = useKeptRef("grpc.next", 0);
  useEffect(() => {
    const open = streams.current;
    return () => {
      let cut = false;
      setCalls((list) =>
        list.map((call) => {
          if (call.status !== "running") return call;
          cut = true;
          return { ...call, status: "cancelled" };
        }),
      );
      if (cut) setLeft(true);
      for (const stream of open.values()) stream.close();
      open.clear();
    };
  }, [setCalls, setLeft]);
  const update = (requestId: number, change: (call: CallRecord) => CallRecord) => {
    if (alive.current) setCalls((list) => list.map((call) => (call.requestId === requestId ? change(call) : call)));
  };

  async function start(params: GrpcCall) {
    const requestId = ++next.current;
    setLeft(false);
    setCalls((list) => [newCall(requestId, params.target, params.method, Date.now()), ...list].slice(0, MAX_CALLS));
    try {
      const stream = await backend.openGrpc(params, {
        onEvent: (event) => update(requestId, (call) => applyGrpc(call, event)),
        onEnd: () => {
          streams.current.delete(requestId);
          update(requestId, (call) =>
            call.status === "running" ? { ...call, status: "failed", failure: { code: "connection_lost" } } : call,
          );
        },
      });
      if (!alive.current) return stream.close();
      streams.current.set(requestId, stream);
    } catch (error) {
      const failure =
        error instanceof SendFailure
          ? { code: error.code, detail: error.detail, diagnosticId: error.diagnosticId }
          : { code: "internal" as const };
      update(requestId, (call) => ({ ...call, status: "failed", failure }));
    }
  }

  function cancel(requestId: number) {
    update(requestId, (call) => (call.status === "running" ? { ...call, status: "cancelled" } : call));
    const stream = streams.current.get(requestId);
    streams.current.delete(requestId);
    stream?.close();
  }

  return { calls, left, start, cancel };
}

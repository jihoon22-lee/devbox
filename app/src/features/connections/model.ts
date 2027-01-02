import { RpcError } from "../../rpc/client";
import type {
  AgentConnection,
  ExternalDelivery,
  ExternalHeader,
  ExternalOperation,
  ExternalState,
} from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { visibleTrustText } from "../projects/visibleTrustText";

export const show = visibleTrustText;
export const protocol = { a2a: "A2A 1.0", agUi: "AG-UI 1.0" };
export const binding = { jsonRpc: "JSON-RPC", httpJson: "HTTP+JSON", sse: "SSE" };
export const state: Record<ExternalState, string> = {
  unknown: "상태 확인 필요",
  submitted: "접수",
  working: "실행 중",
  completed: "완료",
  failed: "실패",
  canceled: "취소됨",
  inputRequired: "입력 필요",
  authRequired: "인증 필요",
  rejected: "거절됨",
  disconnected: "연결 끊김",
};
export const delivery: Record<ExternalDelivery, string> = {
  pending: "응답 대기",
  observed: "응답 확인",
  unconfirmed: "결과 확인 필요",
  stopped: "수신 중단",
  rejected: "거절됨",
};
export const operation: Record<ExternalOperation, string> = {
  send: "메시지 전송",
  resume: "이어서 답하기",
  cancel: "취소 요청",
  lookup: "조회",
};
export const when = (time: number) => new Date(time).toLocaleString("ko-KR");
export function status(h: ExternalHeader) {
  if (h.delivery === "observed") return state[h.state];
  if (h.delivery === "unconfirmed" && h.state !== "disconnected")
    return delivery[h.delivery] + " · 원격 상태 " + state[h.state];
  return delivery[h.delivery];
}
export function rights(c: AgentConnection, h?: ExternalHeader) {
  const active = !!c.config.endpoint && !c.archived && !!c.info;
  const same = !!h && h.connection === c.id && h.version === c.version;
  const observed = same && h.delivery === "observed";
  const send = active && c.config.write && !!c.info?.canSend;
  const lookup = active && c.config.protocol === "a2a";
  return {
    send,
    lookup,
    refresh: lookup && same && !!h.remoteId && h.delivery !== "pending",
    resume: send && observed && h.state === "inputRequired",
    stop: same && c.config.protocol === "agUi" && h.delivery === "pending",
    cancel:
      lookup &&
      observed &&
      !!h.remoteId &&
      c.config.write &&
      c.info?.canCancel &&
      ["working", "submitted", "inputRequired", "authRequired"].includes(h.state),
  };
}
export function problem(error: unknown) {
  return error instanceof RpcError
    ? messageText(error.code, error.detail, error.diagnosticId)
    : "연결과 저장된 기록을 확인하세요.";
}

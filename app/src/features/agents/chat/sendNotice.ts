import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";

export class Blocked extends Error {
  constructor(readonly why: "checking" | "storage" | "changed") {
    super(why);
  }
}

export const asRpcError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));

/** A failed request with an unknown outcome still needs its original number. */
export const unanswered = (error: RpcError) =>
  error.code === "connection_lost" ||
  error.code === "cancelled" ||
  error.code === "result_unknown" ||
  error.code === "internal";

export const asksAgain = (error: unknown) =>
  error instanceof RpcError &&
  (error.code === "agents.folder_trust" || error.code === "agents.work_running" || error.code === "agents.seats_full");

/**
 * Where a text went that the draft does not have any more: to the list of those that may have arrived, or to the end
 * of what the draft holds now.
 */
export type Kept = "listed" | "separate" | "behind";
/** Why the last press did not send. `requestId`: of a request that may still have arrived. */
export interface Notice {
  why: RpcError | "changed" | "uncertain" | "withdrawn" | "repeated" | "storage" | "checking";
  requestId?: string;
  /** The call was refused, but the shared receipt is still unresolved or could not be saved. */
  pendingAfterRefusal?: true;
  kept?: Kept;
}
export function unsentText({ why, kept, pendingAfterRefusal }: Notice): string {
  if (why === "changed") return "다른 창에서 초안이 바뀌었습니다. 최신 초안을 확인한 뒤 다시 보내세요.";
  if (pendingAfterRefusal) return "결과 확인 필요. 이번 요청은 거절됐습니다. 대화와 전송 예약에서 지시를 확인하세요.";
  if (why === "uncertain") return "결과 확인 필요. 대화에서 지시가 전달됐는지 먼저 확인하세요.";
  if (kept === "listed") return "앞의 지시를 보냈는지 확인하지 못했습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.";
  if (why === "checking") return withKept("앞의 지시를 보냈는지 확인하는 중이라 보내지 않았습니다.", kept);
  if (why === "storage") return withKept("보낼 지시를 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 보내세요.", kept);
  if (why === "withdrawn") return withKept("앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.", kept);
  if (why === "repeated") return withKept("이미 보낸 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다.", kept);
  return withKept(messageText(why.code, why.detail, why.diagnosticId), kept);
}
/** Says as well that the draft has more in it than was written there. */
export const withKept = (said: string, kept?: Kept) =>
  kept === "separate"
    ? `${said} 앞의 글은 따로 보관했습니다.`
    : kept === "behind"
      ? `${said} 앞의 글은 지금 쓰던 글 끝에 넣었습니다.`
      : said;

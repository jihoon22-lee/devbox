import type { ChatConversation } from "../../../rpc/gen/rpc";

/** A number of tokens as the head of a conversation says it: in thousands, and from 10,000 on in 만. */
export function tokensText(tokens: number): string {
  if (tokens < 1000) return String(tokens);
  const thousands = Math.round(tokens / 100) / 10;
  if (thousands < 10) return `${thousands}천`;
  return `${Math.round(tokens / 1000) / 10}만`;
}

/** Why the conversation cannot be compacted now, as the daemon would refuse it. `undefined`: it can. */
export function compactBlocked(chat: ChatConversation): string | undefined {
  if (chat.compacting !== null) return "압축하는 중입니다.";
  if (chat.process !== "on") return "도구가 켜져 있을 때 쓸 수 있습니다.";
  if (chat.turn || chat.sending !== null) return "답변이 끝난 뒤에 쓸 수 있습니다.";
  if (chat.requests.length) return "답을 기다리는 요청에 답한 뒤에 쓸 수 있습니다.";
  if (chat.pending.some(({ state }) => state === "asked")) return "바꾼 설정을 확인한 뒤에 쓸 수 있습니다.";
}

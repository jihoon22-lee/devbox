import type { RpcClient } from "../../../rpc/client";
import type { AgentChild } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { openTarget } from "../../../workbench/open";
import { askForRequest } from "../chat/requested";
import { asRpcError } from "../chat/submission";
import type { AgentTask } from "../model";
import { addQuote, QUOTE_REFUSED } from "../quotes/addQuote";

export function openConversation(id: string, request?: number | null) {
  if (!mainWindow()) return openMain({ agent: id, request: request ?? undefined });
  openTarget({ kind: "agent", id }, { place: "preview" });
  if (request !== undefined) askForRequest(id, request ?? undefined);
}
export function failure(error: unknown) {
  const e = asRpcError(error);
  return messageText(e.code, e.detail, e.diagnosticId);
}
export async function interruptChild(client: RpcClient, id: string, generation: number | null) {
  if (generation === null) {
    const chat = await client.call("agents.conversation", { id });
    if (!chat.delegatedBy) throw new Error();
    generation = chat.generation;
  }
  await client.call("agents.interrupt", { id, generation, what: { type: "everything" } });
}

/** No error means the masked answer is in the draft, possibly from another window. */
export async function addResult(
  client: RpcClient,
  task: AgentTask,
  child: AgentChild,
  news?: number,
): Promise<string | undefined> {
  try {
    const { number } = child;
    const title = child.title || child.name;
    const { text } = await client.call("agents.child_result", { id: task.id, number, news });
    if (!text) return "지시에 넣을 답이 없습니다.";
    const result = await addQuote(client, task, { source: { kind: "child", title, number }, raw: text });
    if (result === "added") return;
    return result === "closed" ? "끝난 대화에는 인용을 넣을 수 없습니다." : QUOTE_REFUSED[result];
  } catch (error) {
    return failure(error);
  }
}

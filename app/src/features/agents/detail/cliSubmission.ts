import { type ErrorCode, type RpcClient, RpcError } from "../../../rpc/client";
import { type MutationAttempt, mutationOptions, newAttempt } from "../../../rpc/mutationAttempt";
import { DRAFT_KEY, stored } from "./draftStorage";
import { composingDrafts, draftOf, sharedDraft, stampOf, useDrafts } from "./drafts";
import { writing } from "./writing";

export interface CliAttempt extends MutationAttempt {
  version: number;
  action: "send" | "verify";
}

/** An existing request can only be looked up. The daemon may have forgotten it after a restart. */
export async function prepareCli(
  client: RpcClient,
  task: string,
  value: string,
  checkOnly = false,
): Promise<CliAttempt | undefined> {
  const stamp = stampOf(task);
  const press = newAttempt(client, stamp);
  const revision = useDrafts.getState().revisions[task];
  return writing<CliAttempt | undefined>(() => {
    const current = useDrafts.getState();
    if (
      draftOf(task).text !== value ||
      current.revisions[task] !== revision ||
      stampOf(task) !== stamp ||
      composingDrafts.has(task) ||
      sharedDraft(task) !== "same"
    )
      return;
    if (checkOnly) {
      // A delayed check must never reserve a fresh number or mark a new
      // revision as submitted, even if the editor contains the same words.
      if (!stamp || current.cliAttempts?.[task] !== stamp) return;
      const receipt = stored()?.cliReceipts?.[task];
      if (receipt?.requestId !== stamp || client.daemonId !== press.daemonId) throw new RpcError("result_unknown");
      return { ...receipt, version: revision ?? 0, action: "verify" };
    }
    mutationOptions(client, press, false);
    // A draft created before shared revisions gets its first number under the same lock.
    if (!stamp && current.cliAttempts?.[task]) return;
    if (!stamp) current.set(task, value);
    const requestId = stampOf(task);
    if (!requestId || (!stamp && sharedDraft(task) !== "same")) return;
    const state = stored();
    if (state?.stamps?.[task] !== requestId || !state.text[task]) return;
    const prior = state.cliAttempts?.[task];
    if (prior && prior !== requestId) return;
    const version = useDrafts.getState().revisions[task] ?? 0;
    const cliAttempts = { ...state.cliAttempts, [task]: requestId };
    if (prior) {
      useDrafts.setState({ cliAttempts });
      const receipt = state.cliReceipts?.[task];
      if (!receipt) throw new RpcError("result_unknown");
      return { ...receipt, version, action: "verify" };
    }
    // Persist both the number and its original lifetime under the same lock, before the RPC.
    const attempt = { ...press, requestId };
    const cliReceipts = { ...state.cliReceipts, [task]: attempt };
    try {
      const raw = JSON.stringify({ state: { ...state, cliAttempts, cliReceipts }, version: 0 });
      localStorage.setItem(DRAFT_KEY, raw);
      if (localStorage.getItem(DRAFT_KEY) !== raw) return;
    } catch {
      return;
    }
    useDrafts.setState({ cliAttempts });
    return { ...attempt, version, action: "send" };
  });
}

// Only errors known to precede delivery in agents/send.rs or RPC dispatch.
// New error codes fail closed, as do cancellation, timeout and disconnection.
export const cliRefusals = new Set<ErrorCode>([
  "agents.awaiting_input",
  "agents.tool_starting",
  "agents.bad_state",
  "agents.chat_task",
  "agents.control_characters",
  "agents.exit_command_blocked",
  "agents.input_too_large",
  "agents.not_found",
  "agents.pane_capture_unavailable",
  "agents.session_missing",
  "agents.task_deleted",
  "invalid_params",
  "method_not_found",
  "hello_required",
  "request_capacity",
]);

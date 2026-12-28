import type { ErrorCode } from "../../../rpc/client";
import { composingDrafts, draftOf, reserveCli, sharedDraft, stampOf, useDrafts } from "./drafts";
import { writing } from "./writing";

export interface CliAttempt {
  requestId: string;
  version: number;
  action: "send" | "verify";
}

/** An existing request can only be looked up. The daemon may have forgotten it after a restart. */
export async function prepareCli(task: string, value: string, checkOnly = false): Promise<CliAttempt | undefined> {
  const stamp = stampOf(task);
  const revision = useDrafts.getState().revisions[task];
  return writing(() => {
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
      return { requestId: stamp, version: revision ?? 0, action: "verify" as const };
    }
    // A draft created before shared revisions gets its first number under the same lock.
    if (!stamp && current.cliAttempts?.[task]) return;
    if (!stamp) current.set(task, value);
    const requestId = stampOf(task);
    if (!requestId || (!stamp && sharedDraft(task) !== "same")) return;
    const action = reserveCli(task, requestId);
    if (action) return { requestId, version: useDrafts.getState().revisions[task] ?? 0, action };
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

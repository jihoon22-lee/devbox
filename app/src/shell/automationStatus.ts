import type { RpcClient } from "../rpc/client";
import type { AutomationStatus } from "../rpc/gen/rpc";

// Query only while the user is considering shutdown. No prompts, causes,
// grants or history need to enter the native shell.
export async function readAutomation(client: RpcClient, signal?: AbortSignal): Promise<AutomationStatus> {
  const controller = new AbortController();
  const abort = () => controller.abort();
  if (signal?.aborted) throw new Error("Automatic work request cancelled");
  signal?.addEventListener("abort", abort, { once: true });
  const timeout = setTimeout(abort, 5000);
  try {
    // RPC cancellation is cooperative and may arrive after shutdown.
    const stopped = new Promise<never>((_, reject) => {
      controller.signal.addEventListener("abort", () => reject(new Error("Automatic work counts unavailable")), {
        once: true,
      });
    });
    const status = await Promise.race([
      client.call("workflows.automation_status", {}, { signal: controller.signal }),
      stopped,
    ]);
    if (![status.active, status.executing, status.uncertain].every((n) => Number.isSafeInteger(n) && n >= 0)) {
      throw new Error("Invalid automatic work counts");
    }
    return status;
  } finally {
    signal?.removeEventListener("abort", abort);
    clearTimeout(timeout);
  }
}

export function sameAutomation(a: AutomationStatus | null, b: AutomationStatus | null) {
  // rev also advances on unrelated changes, such as a log update.
  return a?.active === b?.active && a?.executing === b?.executing && a?.uncertain === b?.uncertain;
}

export function automationNotice(status: AutomationStatus | null) {
  if (!status) return "자동 실행 상태를 확인하지 못했습니다.";
  if (!status.active && !status.executing && !status.uncertain) return "";
  return `자동 실행 허용 중 ${status.active}건 · 실행 중 ${status.executing}건 · 결과 확인 필요 ${status.uncertain}건. 데몬이 동작하는 동안 허용한 작업이 계속될 수 있습니다. 데몬이 다시 시작되면 남은 자동 실행을 보류합니다.`;
}

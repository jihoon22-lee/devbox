import type { ChatConversation } from "../../../rpc/gen/rpc";
import { inRegion } from "../../../workbench/regions";
import { shown } from "./unseen";

let offered: (() => void) | undefined;

/** The [중단] of the active pane, while it can be pressed there. Returns what takes it back. */
export function offerStop(run: () => void): () => void {
  offered = run;
  return () => {
    if (offered === run) offered = undefined;
  };
}

/** Whether the key is ours. Otherwise it goes on to what has the focus, as it does in the panel at the bottom. */
export const canStop = (): boolean => !!offered && !inRegion("bottom");

/** False: there is no answer to stop. */
export function stopHere(): boolean {
  offered?.();
  return !!offered;
}

/** What else a stop will end, only while the tool says such work is running. */
function childStopHint(active: { name: string }[], names = false) {
  if (!active.length) return;
  return (
    "맡긴 작업 " +
    active.length +
    "개도 함께 멈춥니다" +
    (names ? ": " + active.map((c) => shown(c.name)).join(", ") : "")
  );
}

export function stopHint(
  chat: ChatConversation | undefined,
  active: { name: string }[] = [],
  names = false,
): string | undefined {
  const children = childStopHint(active, names);
  if (chat?.features.stopsSubagents && chat.work?.some((work) => work.subagent)) {
    return (
      "답변을 중단하면 도구가 따로 실행 중인 에이전트도 끝납니다. 따로 실행 중인 명령은 계속됩니다." +
      (children ? " " + children : "")
    );
  }
  return children;
}

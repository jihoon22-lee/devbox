import type { ChatConversation } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useVisibleClock } from "../../../shell/visibility";
import { type AgentTask, elapsed, failureLabel, toolLabel } from "../model";
import s from "./Chat.module.css";
import { failureText } from "./chatText";

/** How long a tool may give no sign before the line says so. */
const QUIET_MS = 30_000;
const ANSWERING = "답변 중";

/** What the tool of an open conversation is doing, or why it cannot go on. Nothing while it rests. */
export function ProcessLine({
  task,
  conversation,
  preparing,
}: {
  task: AgentTask;
  conversation?: ChatConversation;
  /** A preparation command is running. */
  preparing: boolean;
}) {
  const asked = conversation?.pending.filter((pending) => pending.state === "asked") ?? [];
  const timed =
    !!conversation &&
    (!!conversation.turn || conversation.sending !== null || conversation.compacting !== null || asked.length > 0);
  const clock = useVisibleClock(timed ? 1000 : false);
  const profiles = useRpcQuery("agents.profiles", {});
  // A closed task cannot be opened again, whatever its tool was doing.
  if (!conversation || task.state === "closed") return null;
  const { process, failure, turn, sending, compacting, stopping, generation } = conversation;
  const quiet = (since: number) => clock - since > QUIET_MS;

  if (generation === 0 && task.state === "failed")
    return <Failure title={failureLabel(task.reason, true)} next="[같은 지시로 새 작업]으로 다시 시작하세요." />;
  if (failure && task.state === "failed")
    return <Failure {...failureText(failure, toolLabel(profiles.data?.items, task.profile))} />;
  const line =
    process === "unknown"
      ? "이 버전에서 조작할 수 없는 대화입니다. 내용은 볼 수 있습니다."
      : process === "starting"
        ? preparing
          ? "준비 명령을 실행하는 중…"
          : "대화를 여는 중…"
        : stopping !== null
          ? "중단하는 중…"
          : compacting !== null
            ? !turn && quiet(compacting)
              ? "도구가 압축을 시작했다는 표시가 없습니다."
              : "문맥을 압축하는 중…"
            : turn
              ? ANSWERING
              : sending !== null
                ? quiet(sending)
                  ? "도구가 지시를 받았다는 표시가 없습니다."
                  : "지시를 보내는 중…"
                : asked.some((pending) => quiet(pending.atMs))
                  ? "도구가 바꾼 설정에 답하지 않습니다."
                  : process === "off" && task.state !== "failed"
                    ? "도구를 꺼 두었습니다. 지시를 보내면 이 대화를 이어서 엽니다."
                    : undefined;
  return line ? (
    <div className={s.process}>
      <span role="status">{line}</span>
      {/* Outside what is announced: it changes every second. */}
      {line === ANSWERING && turn && (
        <span> · {elapsed(Math.max(0, Math.floor((clock - turn.startedMs) / 1000)))}</span>
      )}
    </div>
  ) : null;
}

function Failure({ title, next, text }: { title: string; next: string; text?: string }) {
  return (
    <div className={s.process} role="status">
      <strong>{title}</strong>
      <div>{next}</div>
      {text && <div className={s.text}>{text}</div>}
    </div>
  );
}

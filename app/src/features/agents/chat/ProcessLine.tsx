import type { RpcError } from "../../../rpc/client";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { openMain } from "../../../shell/openMain";
import { useVisibleClock } from "../../../shell/visibility";
import { Button } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { useAgentResult } from "../detail/data";
import { type AgentTask, elapsed, failureLabel, ownWorktree, toolLabel } from "../model";
import { repeatDraft, useAgentsUi } from "../ui";
import s from "./Chat.module.css";
import { failureText, startAgain } from "./chatText";
import type { Feed } from "./feed";
import { asRpcError } from "./submission";
import { useAskFirst } from "./useAskFirst";
import { useConversation, usePreparing } from "./useFeed";

/** How long a tool may give no sign before the line says so. */
const QUIET_MS = 30_000;
/** How long a tool may take to stop. */
const STOP_MS = 10_000;
const ANSWERING = "답변 중";

type Props = {
  task: AgentTask;
  conversation?: ChatConversation;
  /** A preparation command is running. */
  preparing: boolean;
  /** Shown in a popout window, where no new task form exists. */
  popout?: boolean;
};

/**
 * What the tool of an open conversation is doing, or why it cannot go on. Nothing while it rests.
 * [재연결] is offered when it failed or has given no sign for too long.
 */
export function ProcessLine({ task, feed, popout }: { task: AgentTask; feed: Feed; popout?: boolean }) {
  const { id } = task;
  const conversation = useConversation(feed);
  const preparing = usePreparing(feed);
  const reopen = useRpcMutation("agents.reopen");
  const ask = useAskFirst();
  const apply = useAgentResult();
  const { state } = useRpcSession();
  const profiles = useRpcQuery("agents.profiles", {});
  // With its generation: a refusal says nothing about a later opening of the conversation.
  const [refusal, setRefusal] = useKept<{ generation: number; error: RpcError } | undefined>(
    `chat.reopen:${id}`,
    undefined,
  );
  // Opens the tool again and sends nothing.
  const reconnect = async (generation: number) => {
    setRefusal(undefined);
    try {
      const reopened = await ask.run(
        "재연결",
        (answers) => reopen.mutateAsync({ id, generation, ...answers }),
        ownWorktree(task),
      );
      if (!reopened) return;
      apply(reopened);
      feed.retry();
    } catch (failed) {
      setRefusal({ generation, error: asRpcError(failed) });
    }
  };
  return (
    <>
      {/* A closed task cannot be opened again, whatever its tool was doing. */}
      {conversation && task.state !== "closed" && (
        <Status
          task={task}
          conversation={conversation}
          preparing={preparing}
          popout={popout}
          tool={toolLabel(profiles.data?.items, task.profile)}
          busy={reopen.isPending || ask.asking || state !== "ready"}
          failure={refusal?.generation === conversation.generation ? refusal.error : undefined}
          onReconnect={() => void reconnect(conversation.generation)}
        />
      )}
      {ask.dialogs}
    </>
  );
}

function Status({
  task,
  conversation,
  preparing,
  popout,
  tool,
  busy,
  failure: refused,
  onReconnect,
}: Props & {
  conversation: ChatConversation;
  tool: string;
  busy: boolean;
  failure?: RpcError;
  onReconnect: () => void;
}) {
  const asked = conversation.pending.filter((pending) => pending.state === "asked");
  const { process, failure, turn, sending, compacting, stopping, generation } = conversation;
  const timed = !!turn || stopping !== null || sending !== null || compacting !== null || asked.length > 0;
  const clock = useVisibleClock(timed ? 1000 : false);
  const quiet = (since: number) => clock - since > QUIET_MS;
  const unanswered = stopping !== null && clock - stopping > STOP_MS;
  const failed = task.state === "failed";
  const stuck =
    failed ||
    process === "unknown" ||
    unanswered ||
    (!turn && ((sending !== null && quiet(sending)) || (compacting !== null && quiet(compacting)))) ||
    asked.some((pending) => quiet(pending.atMs));
  const fresh = generation > 0 && failed && !!failure && startAgain(failure);

  const words =
    generation === 0 && failed
      ? {
          title: failureLabel(task.reason, true),
          next: popout
            ? "[주 창에서 열기]를 누르고 그 창에서 [같은 지시로 새 작업]을 누르세요."
            : "[같은 지시로 새 작업]으로 다시 시작하세요.",
        }
      : failure && failed
        ? failureText(failure, tool, popout)
        : undefined;
  const line = words
    ? undefined
    : process === "unknown"
      ? "Devbox가 이 대화의 도구와 통신하지 못합니다. 내용은 볼 수 있습니다. [재연결]하면 그 도구를 끝내고 이 대화를 이어서 엽니다."
      : process === "starting"
        ? preparing
          ? "준비 명령을 실행하는 중…"
          : "대화를 여는 중…"
        : stopping !== null
          ? unanswered
            ? "도구가 중단에 답하지 않습니다."
            : "중단하는 중…"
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
                  : process === "off" && !failed
                    ? "도구를 꺼 두었습니다. 지시를 보내면 이 대화를 이어서 엽니다."
                    : undefined;

  // The new task form is the main window's.
  const toMain = <Button onClick={() => openMain({ agent: task.id })}>주 창에서 열기</Button>;
  const create = (draft: ReturnType<typeof repeatDraft>) => useAgentsUi.getState().setCreating(true, draft);
  return (
    <>
      {words && <Failure {...words} />}
      {line && (
        <div className={s.process}>
          <span role="status">{line}</span>
          {/* Outside what is announced: it changes every second. */}
          {line === ANSWERING && turn && (
            <span> · {elapsed(Math.max(0, Math.floor((clock - turn.startedMs) / 1000)))}</span>
          )}
        </div>
      )}
      {stuck && (
        <div className={s.status}>
          {/* Without a tool ever started there is nothing to open again. */}
          {generation === 0 ? (
            popout ? (
              toMain
            ) : (
              <Button onClick={() => create(repeatDraft(task))}>같은 지시로 새 작업</Button>
            )
          ) : (
            <>
              <Button disabled={busy} onClick={onReconnect}>
                재연결
              </Button>
              {fresh &&
                (popout ? (
                  toMain
                ) : (
                  // The same folder: it may hold files this conversation made.
                  <Button
                    onClick={() =>
                      create({
                        prompt: task.prompt,
                        profile: task.profile,
                        mode: "cli",
                        ...(task.location === "project"
                          ? { kind: "project", projectId: task.projectId }
                          : { kind: "directory", path: task.workdir }),
                      })
                    }
                  >
                    터미널에서 새로 시작
                  </Button>
                ))}
            </>
          )}
        </div>
      )}
      {stuck && fresh && !popout && (
        <p className={s.note}>
          [재연결]은 이 대화를 이어 엽니다. [터미널에서 새로 시작]은 같은 지시로 새 작업을 만들며 이 대화의 내용은
          이어지지 않습니다.
        </p>
      )}
      {stuck && refused && <p role="alert">{messageText(refused.code, refused.detail, refused.diagnosticId)}</p>}
    </>
  );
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

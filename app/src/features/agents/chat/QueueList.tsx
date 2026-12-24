import { type ReactNode, useEffect, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { ChatContent, ChatConversation, QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { putLast, useSending } from "../detail/drafts";
import { type AgentTask, ownWorktree } from "../model";
import s from "./Chat.module.css";
import { resumable } from "./chatStatus";
import { pausedText } from "./chatText";
import type { Feed } from "./feed";
import { askedHere, asRpcError, returned, returning, returns, unanswered } from "./submission";
import { useAskFirst } from "./useAskFirst";
import { hasFailed, useChatStatus } from "./useChatStatus";
import { useConversation, useFates } from "./useFeed";

/** Instructions whose taking back this window still waits for: their answer settles them. */
const waiting = new Set<string>();

const contentText = (content: ChatContent) =>
  content.type === "text" ? content.text : `/${content.name} ${content.args}`.trim();

/** Puts a text that was taken back at the end of the draft, once. */
function restore(task: string, instruction: string) {
  const text = returned(task, instruction);
  if (text !== undefined) putLast(task, text);
}

/** The instructions that are not finished, in their order, and why they do not go on. */
export function QueueList({ task, feed }: { task: AgentTask; feed: Feed }): ReactNode {
  const conversation = useConversation(feed);
  return conversation ? <Queue task={task} feed={feed} conversation={conversation} /> : null;
}

function Queue({ task, feed, conversation }: { task: AgentTask; feed: Feed; conversation: ChatConversation }) {
  const { id } = task;
  const { paused, items } = conversation.queue;
  const { primary } = useChatStatus(feed, task);
  const change = useRpcMutation("agents.queue");
  const ask = useAskFirst();
  const { state } = useRpcSession();
  const [failure, setFailure] = useKept<RpcError | undefined>(`chat.queue:${id}`, undefined);
  // The texts on their way back are in the storage, which tells nobody.
  const [, setDrawn] = useState(0);
  const redraw = () => setDrawn((drawn) => drawn + 1);
  // An instruction that did not get its answer may have put its text there.
  useSending(({ keys }) => keys[id]);

  const listed = new Set(items.map((item) => item.id));
  const left = returns(id).filter(({ instruction }) => !listed.has(instruction) && !waiting.has(instruction));
  const fates = useFates(
    feed,
    left.map(({ instruction }) => instruction),
  );
  const away = left.map((entry, index) => ({ ...entry, fate: fates[index]! }));
  // A row that left the list after a lost answer: what became of it decides where its text goes.
  useEffect(() => {
    for (const { instruction, fate } of away) {
      if (fate === "notSent" && askedHere(instruction)) restore(id, instruction);
      else if (fate === "sent") returned(id, instruction);
      else continue;
      // What was said about the lost answer no longer holds.
      setFailure(undefined);
    }
  });
  // Offered instead: what this window cannot tell, and what another window asked for, whose draft the text
  // is meant for. That window may be closed by now.
  const lost = away.filter(
    ({ instruction, fate }) => fate === "unsure" || (fate === "notSent" && !askedHere(instruction)),
  );

  const apply = (next: QueueChange) => {
    setFailure(undefined);
    return change.mutateAsync({ id, generation: conversation.generation, change: next });
  };
  const run = (next: QueueChange) => apply(next).catch((failed) => setFailure(asRpcError(failed)));
  /** [계속] may have to ask about the folder's files first. */
  const resume = async () => {
    setFailure(undefined);
    try {
      await ask.run(
        "계속",
        (answers) =>
          change.mutateAsync({ id, generation: conversation.generation, change: { type: "resume" }, ...answers }),
        ownWorktree(task),
      );
    } catch (failed) {
      setFailure(asRpcError(failed));
    }
  };
  /** Keeps the row's text nowhere: an earlier try to take it back is forgotten. */
  const finish = (instruction: string, next: QueueChange) => {
    returned(id, instruction);
    void run(next);
  };
  const takeBack = async (row: QueuedInstruction) => {
    // An earlier try whose answer was lost may be what took the row away.
    const triedBefore = returns(id).some((entry) => entry.instruction === row.id);
    // Kept first: once the daemon withdraws it, the text is nowhere else.
    returning(id, row.id, contentText(row.content));
    waiting.add(row.id);
    try {
      await apply(
        row.state === "unknown"
          ? { type: "settle", instruction: row.id, delivered: false }
          : { type: "remove", instruction: row.id, version: row.version },
      );
      restore(id, row.id);
    } catch (failed) {
      const error = asRpcError(failed);
      if (!unanswered(error) && !(triedBefore && error.code === "agents.instruction_changed")) returned(id, row.id);
      setFailure(error);
    } finally {
      waiting.delete(row.id);
      redraw();
    }
  };

  const shown = !!paused || !!items.length || !!lost.length || !!failure;
  const busy = change.isPending || ask.asking || state !== "ready";
  const button = (name: string, press: () => void, variant?: "primary") => (
    <Button size="sm" variant={variant} disabled={busy} onClick={press}>
      {name}
    </Button>
  );
  const removal = (row: QueuedInstruction) =>
    button("지우기", () => finish(row.id, { type: "remove", instruction: row.id, version: row.version }));
  // The question stays drawn when the list empties meanwhile.
  return (
    <>
      {shown && (
        <section className={s.queue} aria-label="예약 목록">
          {paused && (
            <p className={s.status}>
              <span>{pausedText(paused)}</span>
              {resumable(conversation, hasFailed(task, conversation)) &&
                button("계속", () => void resume(), primary === "queue" ? "primary" : undefined)}
            </p>
          )}
          <ul>
            {items.map((row) => (
              <li key={row.id}>
                <div className={s.text}>{contentText(row.content)}</div>
                <div className={s.status}>
                  {row.state === "queued" && removal(row)}
                  {row.state === "sending" && <span>보내는 중</span>}
                  {row.state === "unknown" && (
                    <>
                      <span>전달 확인 안 됨</span>
                      {button("전달됨으로 표시", () =>
                        finish(row.id, { type: "settle", instruction: row.id, delivered: true }),
                      )}
                      {button("초안으로 되돌리기", () => void takeBack(row))}
                    </>
                  )}
                  {row.state === "refused" && (
                    <>
                      <span>도구가 거절했습니다{row.reason && `: ${row.reason}`}</span>
                      {button("초안으로 되돌리기", () => void takeBack(row))}
                      {removal(row)}
                    </>
                  )}
                </div>
              </li>
            ))}
            {lost.map(({ instruction, text }) => (
              <li key={instruction}>
                <div className={s.text}>{text}</div>
                <p className={s.note}>이 지시가 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요.</p>
                <div className={s.status}>
                  <Button
                    size="sm"
                    onClick={() => {
                      restore(id, instruction);
                      redraw();
                    }}
                  >
                    초안으로 옮기기
                  </Button>
                  <Button
                    size="sm"
                    onClick={() => {
                      returned(id, instruction);
                      redraw();
                    }}
                  >
                    닫기
                  </Button>
                </div>
              </li>
            ))}
          </ul>
          {failure && <p role="alert">{messageText(failure.code, failure.detail, failure.diagnosticId)}</p>}
        </section>
      )}
      {ask.dialogs}
    </>
  );
}

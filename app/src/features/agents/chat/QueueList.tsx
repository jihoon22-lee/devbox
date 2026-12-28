import { type ReactNode, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { ChatQueue, QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { useAgentResult } from "../detail/data";
import { writing } from "../detail/writing";
import { type AgentTask, ownWorktree } from "../model";
import { useQueueVisit } from "../past/moveWriting";
import s from "./Chat.module.css";
import { holdsBack, reservedOf, resumable } from "./chatStatus";
import { pausedText } from "./chatText";
import { contentKey, contentText } from "./content";
import type { Feed } from "./feed";
import { OpenedContext, openedOf } from "./opened";
import { Images } from "./parts/ImageView";
import q from "./Queue.module.css";
import { QueueEdit } from "./QueueEdit";
import { QueueItem } from "./QueueItem";
import { queueOrder, useQueueEdits } from "./queueEditing";
import { usePassedFocus } from "./queueFocus";
import { QueueButton, QueueContext, QueueRow, type QueueWork } from "./queueParts";
import { ReturnStorage, restore, takeBack, useLostReturns } from "./queueReturns";
import { checkRecord, forgetCheck, type RecordCheck, useRecordCheck } from "./recordCheck";
import { asRpcError, returned } from "./submission";
import { PassingButton } from "./toComposer";
import { type FirstAnswers, useAskFirst } from "./useAskFirst";
import { hasFailed, useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";

/** The instructions that are not finished, in their order, and why they do not go on. */
export function QueueList({ task, feed }: { task: AgentTask; feed: Feed }): ReactNode {
  const queue = useConversation(feed, (now) => now.queue);
  return queue ? <Queue key={task.id} task={task} feed={feed} queue={queue} /> : null;
}

/** The rows before and behind the one that is being edited, which keeps its place after it left the queue. */
function useSplit(items: QueuedInstruction[], edited: string | undefined) {
  const ordered = queueOrder(items);
  /** The rows that were ahead of it while it was listed. */
  const were = useRef<string[]>([]);
  const at = ordered.findIndex((item) => item.id === edited);
  const before = at >= 0 ? at : ordered.findLastIndex((item) => were.current.includes(item.id)) + 1;
  useLayoutEffect(() => {
    if (at >= 0) were.current = ordered.slice(0, at).map((item) => item.id);
  });
  if (edited === undefined) return { ahead: ordered, behind: [] };
  return { ahead: ordered.slice(0, before), behind: ordered.slice(at >= 0 ? before + 1 : before) };
}

const LEFT = {
  sent: "도구의 기록에 있어 대화에 넣었습니다.",
  notSent: "다른 창에서 이 지시를 초안으로 되돌렸습니다.",
  unsure: "이 지시가 목록에 없습니다. 대화에서 확인하세요.",
};
/** What a look into the record of the tool found, until the user does the next thing. */
function CheckedLine({ task, check }: { task: string; check?: RecordCheck }) {
  const left = check?.state === "left" ? check.fate : undefined;
  useEffect(() => {
    if (!left) return;
    const clear = () => forgetCheck(task);
    window.addEventListener("pointerdown", clear, true);
    window.addEventListener("keydown", clear, true);
    return () => {
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("keydown", clear, true);
    };
  }, [left, task]);
  return (
    <div role="status" className={s.note}>
      {left && LEFT[left]}
    </div>
  );
}

/** Of an instruction that is not listed and was not seen to arrive. `off`: no connection, so it may arrive unseen. */
function LostNote({
  off,
  notSent,
  restore,
  close,
}: {
  off: boolean;
  notSent?: boolean;
  restore(): void;
  close(): void;
}) {
  return (
    <>
      <p className={s.note}>
        {notSent
          ? "보내지 않은 지시를 따로 보관했습니다."
          : "이 지시가 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요."}
      </p>
      <div className={s.status}>
        <PassingButton size="sm" off={off} onClick={restore}>
          초안으로 옮기기
        </PassingButton>
        <PassingButton size="sm" off={off} onClick={close}>
          닫기
        </PassingButton>
      </div>
    </>
  );
}

function Queue({ task, feed, queue }: { task: AgentTask; feed: Feed; queue: ChatQueue }) {
  const { id } = task;
  const { paused, items } = queue;
  const { primary, row: status } = useChatStatus(feed, task);
  const resumes = useConversation(feed, (now) => resumable(now, hasFailed(task, now)));
  const tool = useConversation(feed, (now) => now.tool);
  const queued = useRpcMutation("agents.queue");
  const reopen = useRpcMutation("agents.reopen");
  const apply = useAgentResult();
  const ask = useAskFirst();
  const { state } = useRpcSession();
  const [failure, setFailure] = useKept<RpcError | string | undefined>(`chat.queue:${id}`, undefined);
  const listId = useId();
  /** The user opened the line that a low pane has for the list while a request waits. */
  const [opened, setOpened] = useState(false);
  /** The button whose press is on its way. */
  const [busy, setBusy] = useState<string>();
  // The texts on their way back are in the storage, which tells nobody.
  const [, setDrawn] = useState(0);
  const redraw = () => setDrawn((drawn) => drawn + 1);
  const afterRestore = (ok: boolean) => {
    setFailure(ok ? undefined : "결과 확인 필요. 초안에 저장하지 못해 예약한 글을 따로 보관했습니다.");
    redraw();
  };
  const lost = useLostReturns(feed, items, afterRestore);
  const check = useRecordCheck(id);
  const edited = useQueueEdits(({ edits }) => edits[id]?.instruction);
  const { ahead, behind } = useSplit(items, edited);
  const focused = useRef<string>(undefined);
  const [unfinished, setUnfinished] = useState<string>();
  const { list, passed } = usePassedFocus();
  const visit = useQueueVisit((state) => (state.request?.task === id ? state.request : undefined));
  const section = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    if (!visit) return;
    useQueueVisit.setState({ request: undefined });
    setOpened(true);
    section.current?.focus();
  }, [visit]);

  const off = busy !== undefined || ask.asking || state !== "ready";
  const generation = () => feed.conversation()?.generation ?? 0;
  const change = (next: QueueChange, answers?: FirstAnswers, of = generation()) =>
    queued.mutateAsync({ id, generation: of, change: next, ...answers });
  const press = (key: string, run: () => Promise<unknown>) => {
    if (off) return;
    setBusy(key);
    setFailure(undefined);
    void (async () => {
      try {
        // Until the list is read again it is drawn as it was, and a second press would come too late.
        if (await run()) await feed.restate();
      } catch (failed) {
        setFailure(failed instanceof ReturnStorage ? failed.message : asRpcError(failed));
      } finally {
        setBusy(undefined);
      }
    })();
  };
  /** [계속] may have to ask about the folder's files first. */
  const resume = () => {
    // Of the press: an answer to a question holds for what was asked about.
    const of = generation();
    return ask.run("계속", (answers) => change({ type: "resume" }, answers, of), ownWorktree(task));
  };
  const reserved = reservedOf(queue).map((item) => item.id);
  const unsure = items.filter((item) => item.state === "unknown");
  const work: QueueWork = {
    status,
    reserved,
    // One that was not found is for the user to settle.
    first:
      primary === "check"
        ? unsure.find((item) => check?.state !== "notFound" || check.instruction !== item.id)?.id
        : undefined,
    off,
    busy,
    press,
    change,
    takeBack: async (item) => {
      try {
        await takeBack(id, item, change);
      } finally {
        redraw();
      }
      return true;
    },
    check: (instruction) =>
      checkRecord(feed, instruction, async (of) => {
        const opened = await ask.run(
          "재연결",
          (answers) => reopen.mutateAsync({ id, generation: of, ...answers }),
          ownWorktree(task),
        );
        if (!opened) return false;
        apply(opened);
        feed.retry();
        return true;
      }),
    edit: ({ id: instruction, content, version }) => {
      const command = content.type === "command" ? content.name : undefined;
      useQueueEdits.getState().set(id, {
        instruction,
        version,
        original: contentKey(content),
        text: contentText(content),
        command,
        images: content.type === "text" ? content.images : undefined,
      });
      const current = useQueueEdits.getState().edits[id]?.instruction;
      focused.current = current === instruction ? instruction : undefined;
      setUnfinished(current !== instruction ? current : undefined);
    },
    focused,
    passed,
  };

  const rows = (some: QueuedInstruction[]) =>
    some.map((item) => <QueueItem key={item.id} feed={feed} task={task} item={item} />);
  const listed = !!items.length || !!lost.length || edited !== undefined;
  // The rows themselves say what else became of a check.
  const checks = check?.state === "reading" || check?.state === "left";
  // Said only while it holds something back.
  const stopped = holdsBack(queue) ? paused : null;
  const shown = !!stopped || listed || !!failure || checks;
  /** Nothing in the list has to be settled or is being written. */
  const folds =
    reserved.length > 0 &&
    !failure &&
    !checks &&
    !lost.length &&
    edited === undefined &&
    !items.some((item) => item.state === "unknown" || item.state === "refused");
  // The question stays drawn when the list empties meanwhile.
  return (
    <>
      {shown && (
        <QueueContext.Provider value={work}>
          <OpenedContext.Provider value={openedOf(id)}>
            <section
              className={q.queue}
              ref={section}
              tabIndex={-1}
              data-queue
              aria-label="예약 목록"
              data-folded={(folds && !opened) || undefined}
            >
              {folds && (
                <Button
                  size="sm"
                  className={q.fold}
                  aria-expanded={opened}
                  aria-controls={listId}
                  onClick={() => setOpened(!opened)}
                >
                  전송 예약 {reserved.length}개
                </Button>
              )}
              {(!!stopped || reserved.length > 0) && (
                <div className={s.status}>
                  {reserved.length > 0 && <span data-count>전송 예약 {reserved.length}개</span>}
                  {stopped && <span>{pausedText(stopped, tool ?? "")}</span>}
                  {stopped && resumes && (
                    <QueueButton
                      key="resume"
                      variant={primary === "queue" ? "primary" : undefined}
                      name="계속"
                      waits="계속하는 중…"
                      run={resume}
                    />
                  )}
                  {!stopped && (
                    <QueueButton
                      key="pause"
                      name="예약 멈추기"
                      waits="멈추는 중…"
                      run={() => change({ type: "pause" })}
                    />
                  )}
                </div>
              )}
              {unfinished && unfinished === edited && (
                <div role="status" className={s.status}>
                  <span>고치던 지시를 먼저 저장하거나 취소하세요.</span>
                  <Button
                    size="sm"
                    onClick={() => {
                      list.current?.querySelector("textarea")?.focus();
                      setUnfinished(undefined);
                    }}
                  >
                    고치던 지시로 이동
                  </Button>
                </div>
              )}
              {listed && (
                <ul ref={list} id={listId} aria-label="전송 예약">
                  {/* Three places that stay: rows that come and go never move the box somebody writes in. */}
                  {rows(ahead)}
                  <QueueEdit feed={feed} task={task} />
                  {rows(behind)}
                  {lost.map((entry) => (
                    <QueueRow key={entry.owner ?? entry.instruction} instruction={entry.instruction}>
                      <div className={s.text}>{entry.text}</div>
                      <Images task={id} images={entry.images} />
                      {entry.fate === "reading" && !entry.notSent ? (
                        <p className={s.note}>지시가 어떻게 되었는지 확인하는 중…</p>
                      ) : (
                        <LostNote
                          notSent={entry.notSent}
                          off={state !== "ready" && !entry.notSent}
                          restore={() => {
                            void restore(id, entry.instruction, entry).then((ok) => afterRestore(!!ok));
                          }}
                          close={() => {
                            void writing(() => returned(id, entry.instruction, entry)).then(redraw);
                          }}
                        />
                      )}
                    </QueueRow>
                  ))}
                </ul>
              )}
              <CheckedLine task={id} check={check} />
              {failure && (
                <p role="alert">
                  {typeof failure === "string"
                    ? failure
                    : messageText(failure.code, failure.detail, failure.diagnosticId)}
                </p>
              )}
            </section>
          </OpenedContext.Provider>
        </QueueContext.Provider>
      )}
      {ask.dialogs}
    </>
  );
}

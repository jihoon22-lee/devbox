import { type ReactNode, useEffect, useMemo, useRef } from "react";
import type { RpcError } from "../../../rpc/client";
import type { ChatQueue } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Kbd } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { usePane } from "../../../workbench/pane";
import { usePreferences } from "../../settings/preferences";
import { keysText } from "../detail/composeKey";
import detail from "../detail/Detail.module.css";
import { type Draft, draftOf, markSending, useDrafts, useSending } from "../detail/drafts";
import { type AgentTask, ownWorktree } from "../model";
import { ChatEditor, type ChatEditorHandle } from "./ChatEditor";
import { useList } from "./ChatList";
import { contentKey, contentOf } from "./content";
import type { Feed } from "./feed";
import { useRequested } from "./requested";
import { asRpcError, isOut, known, pending, settled, submission, textHash, unanswered } from "./submission";
import { useAskFirst } from "./useAskFirst";
import { useConversation, useDelivered } from "./useFeed";

/** Why the last press did not send. `requestId`: of a request that may still have arrived. */
type Notice = { error: RpcError; requestId: string } | "withdrawn";

const plain = ({ text }: Draft) => contentOf({ text });
/**
 * Whether the draft went out as a text that has no answer yet, and only a list that came later marked it. The next
 * press repeats that text then: it may have arrived, and as a command it would be a second instruction.
 */
const isOutAsText = (task: string, draft = draftOf(task)) => !!draft.late && isOut(task, contentKey(plain(draft)));

/** Forgets the numbers the daemon is seen to have: those requests did arrive. */
function useArrived(
  task: string,
  queue: ChatQueue | undefined,
  delivered: ReadonlySet<string>,
  setNotice: (next: (now: Notice | undefined) => Notice | undefined) => void,
) {
  useEffect(() => {
    const ids = [...(queue?.items.map((item) => item.id) ?? []), ...delivered];
    for (const { requestId, hash } of known(task, ids)) {
      const draft = draftOf(task);
      const contents = draft.late ? [contentOf(draft), plain(draft)] : [contentOf(draft)];
      if (contents.some((content) => textHash(contentKey(content)) === hash)) useDrafts.getState().set(task, "");
      // What was said about the lost answer no longer holds.
      setNotice((now) => (now && now !== "withdrawn" && now.requestId === requestId ? undefined : now));
    }
  }, [task, queue, delivered, setNotice]);
}

const NONE: readonly string[] = [];

/** The names of the tool's commands. */
function useCommands(feed: Feed): readonly string[] {
  // As one text, which stays the same while the conversation is read again and again.
  const told = useConversation(feed, (now) => now.commands?.map((command) => command.name).join("\n"));
  return useMemo(() => (told ? told.split("\n") : NONE), [told]);
}

/**
 * Where the instructions of an open conversation are written. One button says what a press does:
 * send now, or wait in the queue for the answer that is being made.
 */
export function Composer({
  task,
  feed,
  focusRequest,
}: {
  task: AgentTask;
  feed: Feed;
  focusRequest?: number;
}): ReactNode {
  const { id } = task;
  const generation = useConversation(feed, (now) => now.generation);
  const turn = useConversation(feed, (now) => now.turn);
  const process = useConversation(feed, (now) => now.process);
  const interrupting = useConversation(feed, (now) => now.interrupting);
  /** Something other than a turn that a new instruction has to wait for. */
  const held = useConversation(
    feed,
    (now) => now.requests.length > 0 || now.sending !== null || now.compacting !== null,
  );
  const queue = useConversation(feed, (now) => now.queue);
  const list = useList();
  const delivered = useDelivered(feed);
  const written = useDrafts((state) => !!state.text[id]?.trim());
  const submit = useRpcMutation("agents.submit");
  const interrupt = useRpcMutation("agents.interrupt");
  const ask = useAskFirst();
  const { state } = useRpcSession();
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  // Both kept by the pane, so that they are there after a look at another tab.
  const [notice, setNotice] = useKept<Notice | undefined>(`chat.notice:${id}`, undefined);
  const [unstopped, setUnstopped] = useKept<{ turn: string; error: RpcError } | undefined>(
    `chat.stop:${id}`,
    undefined,
  );
  // Outside this screen: after a look at another tab the same text is not offered again.
  const sending = useSending((state) => !!state.keys[id]);
  useArrived(id, queue, delivered, setNotice);
  const commands = useCommands(feed);
  const outAsText = useDrafts(() => isOutAsText(id));
  const editor = useRef<ChatEditorHandle>(null);
  const { focusRequest: opened, holdsFocus } = usePane();
  const requested = useRequested(id);
  // A conversation that was opened can be written in at once, as a shell can, unless a notice leads to a request.
  // biome-ignore lint/correctness/useExhaustiveDependencies: Once it was gone there, the composer has no claim.
  useEffect(() => {
    if (opened !== undefined && !requested && holdsFocus()) editor.current?.focus();
  }, [opened, holdsFocus]);

  const busy = !!turn || !!held;
  // The process line says why.
  const blocked =
    generation === undefined ||
    task.state === "failed" ||
    process === "unknown" ||
    process === "starting" ||
    state !== "ready";
  const send = () => {
    const draft = draftOf(id);
    if (generation === undefined || blocked || !draft.text.trim() || useSending.getState().keys[id]) return;
    const content = isOutAsText(id, draft) ? plain(draft) : contentOf(draft);
    // From here on the mark is the draft's own: a window that is opened anew repeats the command too.
    if (content.type === "command" && draft.late)
      useDrafts.getState().write(id, draft.text, { name: content.name, origin: draft.origin });
    // What happens after the answer goes by this alone: the screen may show another task by then.
    const sent = { task: id, version: draftOf(id).version };
    const { requestId, how } = submission(sent.task, contentKey(content), busy ? "queue" : "send");
    markSending(sent.task, true);
    setNotice(undefined);
    setUnstopped(undefined);
    // Awaited: callbacks given to `mutate` are not called once the tab is hidden.
    void (async () => {
      try {
        const row = await ask.run(
          "보내기",
          (answers) =>
            submit.mutateAsync({
              id: sent.task,
              requestId,
              generation,
              content,
              how: { type: how },
              ...answers,
            }),
          ownWorktree(task),
        );
        // Cancelled: the text and its number stay for the next press.
        if (!row) return;
        settled(requestId);
        if (row.state === "withdrawn") return setNotice("withdrawn");
        if (draftOf(sent.task).version === sent.version) useDrafts.getState().set(sent.task, "");
        // Its row is at the end. One that waits in the queue has none yet.
        if (how === "send") list.toEnd();
      } catch (failed) {
        const error = asRpcError(failed);
        if (!unanswered(error)) settled(requestId);
        // Seen to have arrived already: nothing is left to confirm.
        else if (!pending(requestId)) return;
        setNotice({ error, requestId });
      } finally {
        markSending(sent.task, false);
      }
    })();
  };
  const stop = async (of: string, generation: number) => {
    setUnstopped(undefined);
    try {
      await interrupt.mutateAsync({ id, generation, what: { type: "turn", turn: of } });
    } catch (failed) {
      setUnstopped({ turn: of, error: asRpcError(failed) });
    }
  };
  const asked = interrupt.variables;
  const stopping =
    !!interrupting ||
    (interrupt.isPending && asked?.id === id && asked.what.type === "turn" && asked.what.turn === turn?.id);
  return (
    <>
      <form
        className={detail.compose}
        onSubmit={(event) => {
          event.preventDefault();
          editor.current?.submit();
        }}
      >
        <ChatEditor
          key={id}
          ref={editor}
          task={id}
          placeholder={`다음 지시를 쓰세요. ${keysText(enterSends, "보내기")}`}
          commands={commands}
          outAsText={outAsText}
          focusRequest={focusRequest}
          onSubmit={send}
        />
        <Button type="submit" variant="primary" disabled={blocked || !written || sending}>
          {busy ? "전송 예약" : "보내기"} <Kbd keys={enterSends ? ["Enter"] : ["Ctrl", "Enter"]} />
        </Button>
        {turn && generation !== undefined && (
          <Button disabled={stopping || state !== "ready"} onClick={() => void stop(turn.id, generation)}>
            {stopping ? "중단하는 중…" : "중단"}
          </Button>
        )}
        {notice && <p role="alert">{noticeLine(notice)}</p>}
        {/* Not said over another answer. */}
        {unstopped && (!turn || turn.id === unstopped.turn) && <p role="alert">{stopLine(unstopped.error)}</p>}
      </form>
      {/* Outside the form: a key pressed in a dialog is not one pressed in the box. */}
      {ask.dialogs}
    </>
  );
}

const failureText = (error: RpcError) => messageText(error.code, error.detail, error.diagnosticId);
const noticeLine = (notice: Notice) =>
  notice === "withdrawn"
    ? "앞서 되돌린 지시라 보내지 않았습니다. 다시 누르면 새로 보냅니다."
    : failureText(notice.error);
// The daemon's words for `turn_over` are written for steering.
const stopLine = (error: RpcError) =>
  error.code === "agents.turn_over" ? "답변이 이미 끝났습니다" : failureText(error);

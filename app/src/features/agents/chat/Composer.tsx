import { type MouseEvent, type ReactNode, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, ConfirmDialog } from "../../../ui";
import { usePane } from "../../../workbench/pane";
import { usePreferences } from "../../settings/preferences";
import { activeChildren, childTitle } from "../delegation/childText";
import { useChildrenQuery } from "../delegation/useChildren";
import { isModifier, keysText } from "../detail/composeKey";
import detail from "../detail/Detail.module.css";
import { useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { ChangedQuotes } from "../quotes/ChangedQuotes";
import { ChatEditor, type ChatEditorHandle } from "./ChatEditor";
import { commandSource } from "./commandSource";
import type { Feed } from "./feed";
import { searchOf } from "./folderSearch";
import { FileButton, PartsRow } from "./parts/PartsRow";
import { partsOf, useParts } from "./parts/parts";
import { uploadsOf, usePicks } from "./parts/upload";
import { useTakeFiles } from "./parts/useDropFiles";
import { pathSource } from "./pathSource";
import { useRequested } from "./requested";
import { SendButtons } from "./SendButtons";
import { SuggestLine } from "./SuggestLine";
import { stopHint } from "./stop";
import { isOutAsText } from "./submission";
import type { SuggestNow } from "./suggest";
import { ToComposerContext } from "./toComposer";
import { useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";
import { type SendHow, useSend } from "./useSend";

const NONE: readonly string[] = [];

/**
 * The tool's commands, as the names that can be marked, and what is offered while a word is written: one of
 * them, or a file of the task's folder.
 */
function useCommands(feed: Feed, client: RpcClient, task: string) {
  // The same array while the conversation is read again and again.
  const commands = useConversation(feed, (now) => now.commands) ?? null;
  const paths = useMemo(() => pathSource(searchOf(client, task)), [client, task]);
  return useMemo(
    () => ({ names: commands?.map(({ name }) => name) ?? NONE, suggest: [commandSource(commands), paths] }),
    [commands, paths],
  );
}

/** Where the instructions of an open conversation are written, with what can be done with the text now. */
export function Composer({
  task,
  feed,
  focusRequest,
  popout,
}: {
  task: AgentTask;
  feed: Feed;
  focusRequest?: number;
  popout?: boolean;
}): ReactNode {
  const { id } = task;
  const client = useRpc();
  const take = useTakeFiles(task, feed);
  const { compose } = useChatStatus(feed, task);
  const { send, stopFirst, busy, sending, uncertain, refusal, dialogs, review } = useSend(feed, task);
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const { names, suggest } = useCommands(feed, client, id);
  const tool = useConversation(feed, (now) => now.tool) ?? "";
  const delegates = useConversation(feed, (chat) => chat.delegates);
  const list = useChildrenQuery(id, !!delegates);
  const unknown = delegates && (list.isError || !list.data);
  const active = activeChildren(delegates ? list.data : undefined).map((c) => ({
    id: c.task!,
    name: childTitle(c, list.data!.children),
  }));
  const toolWarning = useConversation(feed, (chat) => stopHint(chat));
  const [suggesting, setSuggesting] = useState<SuggestNow>();
  const outAsText = useDrafts(() => isOutAsText(id));
  const editor = useRef<ChatEditorHandle>(null);
  const toComposer = useContext(ToComposerContext);
  const { focusRequest: opened, holdsFocus } = usePane();
  const requested = useRequested(id);
  // A conversation that was opened can be written in at once, as a shell can, unless a notice leads to a request.
  // biome-ignore lint/correctness/useExhaustiveDependencies: Once it was gone there, the composer has no claim.
  useEffect(() => {
    if (opened !== undefined && !requested && holdsFocus()) editor.current?.focus();
  }, [opened, holdsFocus]);

  /** What the last press of a button or a key does once the editor has every letter: what it said at the press. */
  const pressed = useRef<() => void>(undefined);
  // A picker or a preview would take the focus away with the syllable still in the input method.
  const composingComment = useRef<HTMLElement>(null);
  const holdFiles = (event: MouseEvent) => {
    if (composingComment.current?.isConnected && event.target !== composingComment.current) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (editor.current?.composing() && event.target instanceof Element && event.target.closest("[data-parts]")) {
      event.preventDefault();
      event.stopPropagation();
    }
  };
  const selectionAtPress = (run: () => void) => {
    const parts = partsOf(id);
    const picks = uploadsOf(id);
    const box = editor.current;
    return () => {
      if (box === editor.current && parts === partsOf(id) && picks === uploadsOf(id)) run();
    };
  };
  const press = (run: () => void) => {
    pressed.current = selectionAtPress(run);
    editor.current?.submit();
  };
  /** Of a button that sends: it goes grey, and the next thing to do is to write. */
  const pressSend = (run: () => void) => {
    press(run);
    editor.current?.focus();
  };
  const sendAs = (how: SendHow) => {
    if (compose.state === "open") send(how);
  };
  const sendNow = () => sendAs(compose.how);
  /** The turn to stop, of the task it was asked for. */
  const generation = useConversation(feed, (now) => now.generation);
  const turnId = useConversation(feed, (now) => now.turn?.id);
  const revision = useDrafts((state) => state.revisions[id]);
  const mark = useDrafts((state) => state.marks[id]);
  const parts = useParts((state) => state.parts[id]);
  const picks = usePicks(id);
  const question = (turn: string) => ({
    task: id,
    stops: active,
    toolWarning,
    turn,
    generation: feed.conversation()?.generation,
    revision: useDrafts.getState().revisions[id],
    mark: useDrafts.getState().marks[id],
    parts: useParts.getState().parts[id],
    picks: uploadsOf(id),
  });
  const [asked, setAsked] = useState<ReturnType<typeof question>>();
  if (
    asked &&
    (asked.task !== id ||
      unknown ||
      asked.toolWarning !== toolWarning ||
      asked.generation !== generation ||
      asked.turn !== turnId ||
      asked.revision !== revision ||
      asked.mark !== mark ||
      asked.parts !== parts ||
      asked.picks !== picks)
  )
    setAsked(undefined);
  const stopNote = useConversation(feed, (chat) => stopHint(chat, asked?.stops, true));
  const agreed = (checked: ReturnType<typeof question>) => {
    setAsked(undefined);
    toComposer();
    // The original names and IDs survive quote review. The daemon checks them in the stop transaction.
    stopFirst(
      checked.turn,
      checked.stops.map((c) => c.id),
      (running) => {
        setAsked({ ...checked, stops: running.map(({ id, title }) => ({ id, name: title })) });
      },
    );
  };
  return (
    <>
      <form
        className={detail.compose}
        onCompositionStartCapture={(event) => {
          if (event.target instanceof HTMLElement && event.target.closest("[data-quote]"))
            composingComment.current = event.target;
        }}
        onCompositionEndCapture={() => {
          composingComment.current = null;
        }}
        onMouseDownCapture={holdFiles}
        onClickCapture={holdFiles}
        onSubmit={(event) => {
          event.preventDefault();
          if (!composingComment.current?.isConnected) pressSend(sendNow);
        }}
        onKeyDownCapture={(event) => {
          // Whether this key sends is for the editor to say. One that is held never does.
          if (!isModifier(event) && !event.repeat) pressed.current = selectionAtPress(sendNow);
        }}
      >
        <PartsRow key={`parts-${id}`} tool={tool} task={task} disabled={busy} />
        <ChatEditor
          onFiles={take}
          key={id}
          ref={editor}
          task={id}
          placeholder={`다음 지시를 쓰세요. ${keysText(enterSends, "보내기")}, / 명령, @ 파일`}
          commands={names}
          outAsText={outAsText}
          suggest={suggest}
          onSuggest={setSuggesting}
          focusRequest={focusRequest}
          onSubmit={() => pressed.current?.()}
          // What came of a search for files is said also in a command.
          besideCommand={suggesting?.source === "path"}
        >
          {suggesting && <SuggestLine now={suggesting} task={task} tool={tool} popout={popout} />}
        </ChatEditor>
        <FileButton key={`files-${id}`} take={take} />
        <SendButtons
          task={task}
          feed={feed}
          busy={busy}
          sending={sending}
          checkingQuotes={review.reading}
          onSteer={(turn) => pressSend(() => sendAs({ steer: turn }))}
          onInstead={(turn) =>
            press(() => {
              if (unknown) return;
              const checked = question(turn);
              if (!active.length && !toolWarning) agreed(checked);
              else setAsked(checked);
            })
          }
        />
        {unknown && (
          <p role="status">
            {list.isError ? "맡긴 작업을 확인하지 못했습니다." : "맡긴 작업을 확인하는 중…"}{" "}
            <Button
              size="sm"
              aria-disabled={list.isFetching || undefined}
              onClick={() => !list.isFetching && void list.refetch()}
            >
              맡긴 작업 다시 확인
            </Button>
          </p>
        )}
        {compose.reason && <p>{compose.reason}</p>}
        {uncertain && (
          <p role="alert">
            앞에 보낸 지시가 닿았는지 확인하지 못했습니다. 다시 보내면 그림이나 인용이 두 번 갈 수 있습니다.
          </p>
        )}
        {refusal && <p role="alert">{refusal}</p>}
      </form>
      {/* Outside the form: a key pressed in a dialog is not one pressed in the box. */}
      <ConfirmDialog
        open={asked?.task === id}
        title="중단하고 보낼까요?"
        body={`지금 답변을 중단하고, 끝난 것을 확인한 뒤 이 지시 하나를 보냅니다. 예약한 지시는 멈춘 채로 남습니다.${stopNote ? ` ${stopNote}` : ""}`}
        confirmLabel="중단하고 보내기"
        onConfirm={() => asked && agreed(asked)}
        onCancel={() => setAsked(undefined)}
      />
      {review.question && (
        <ChangedQuotes
          task={task}
          quotes={review.question.quotes}
          onCancel={review.cancel}
          onSend={review.question.approve}
        />
      )}
      {dialogs}
    </>
  );
}

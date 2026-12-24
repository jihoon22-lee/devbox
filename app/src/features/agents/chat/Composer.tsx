import { type ReactNode, useContext, useEffect, useMemo, useRef, useState } from "react";
import { useRpc } from "../../../rpc/RpcProvider";
import { ConfirmDialog } from "../../../ui";
import { usePane } from "../../../workbench/pane";
import { usePreferences } from "../../settings/preferences";
import { isModifier, keysText } from "../detail/composeKey";
import detail from "../detail/Detail.module.css";
import { useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { ChatEditor, type ChatEditorHandle } from "./ChatEditor";
import { useList } from "./ChatList";
import { commandSource } from "./commandSource";
import type { Feed } from "./feed";
import { useRequested } from "./requested";
import { SendButtons } from "./SendButtons";
import { SuggestLine } from "./SuggestLine";
import { lastRun, stopAndSend } from "./stopAndSend";
import { isOutAsText } from "./submission";
import type { SuggestNow } from "./suggest";
import { ToComposerContext } from "./toComposer";
import { useChatStatus } from "./useChatStatus";
import { useConversation } from "./useFeed";
import { type SendHow, useSend } from "./useSend";

const NONE: readonly string[] = [];

/** The tool's commands: the names that can be marked, and what is offered while one is written. */
function useCommands(feed: Feed) {
  // The same array while the conversation is read again and again.
  const commands = useConversation(feed, (now) => now.commands) ?? null;
  return useMemo(
    () => ({ names: commands?.map(({ name }) => name) ?? NONE, suggest: [commandSource(commands)] }),
    [commands],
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
  const list = useList();
  const { compose } = useChatStatus(feed, task);
  const { send, busy, refusal, dialogs } = useSend(feed, task);
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const { names, suggest } = useCommands(feed);
  const tool = useConversation(feed, (now) => now.tool) ?? "";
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

  /** What a button does once the editor has every letter. Of the press alone: a key does what the status says. */
  const pressed = useRef<() => void>(undefined);
  const press = (run: () => void) => {
    pressed.current = run;
    editor.current?.submit();
  };
  const sendAs = (how: SendHow) => {
    if (compose.state === "open") send(how);
  };
  const submitted = () => {
    const run = pressed.current ?? (() => sendAs(compose.how));
    pressed.current = undefined;
    run();
  };
  /** The turn to stop, of the task it was asked for. */
  const [asked, setAsked] = useState<{ task: string; turn: string }>();
  const shown = useRef(id);
  shown.current = id;
  const stopFirst = async (turn: string) => {
    setAsked(undefined);
    toComposer();
    await stopAndSend(client, feed, turn);
    if (lastRun(id).sent && shown.current === id) list.toEnd();
  };
  return (
    <>
      <form
        className={detail.compose}
        onSubmit={(event) => {
          event.preventDefault();
          press(() => sendAs(compose.how));
        }}
        onKeyDownCapture={(event) => {
          // A press that sent nothing after all has no part in what this key does.
          if (!isModifier(event)) pressed.current = undefined;
        }}
      >
        <ChatEditor
          key={id}
          ref={editor}
          task={id}
          placeholder={`다음 지시를 쓰세요. ${keysText(enterSends, "보내기")}`}
          commands={names}
          outAsText={outAsText}
          suggest={suggest}
          onSuggest={setSuggesting}
          focusRequest={focusRequest}
          onSubmit={submitted}
        >
          {suggesting && <SuggestLine now={suggesting} task={task} tool={tool} popout={popout} />}
        </ChatEditor>
        <SendButtons
          task={task}
          feed={feed}
          busy={busy}
          onSteer={(turn) => press(() => sendAs({ steer: turn }))}
          onInstead={(turn) => press(() => setAsked({ task: id, turn }))}
        />
        {refusal && <p role="alert">{refusal}</p>}
      </form>
      {/* Outside the form: a key pressed in a dialog is not one pressed in the box. */}
      <ConfirmDialog
        open={asked?.task === id}
        title="중단하고 보낼까요?"
        body="지금 답변을 중단하고, 끝난 것을 확인한 뒤 이 지시 하나를 보냅니다. 예약한 지시는 멈춘 채로 남습니다."
        confirmLabel="중단하고 보내기"
        onConfirm={() => asked && void stopFirst(asked.turn)}
        onCancel={() => setAsked(undefined)}
      />
      {dialogs}
    </>
  );
}

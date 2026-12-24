import { createContext, type ReactNode, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type {
  ChatAnswer,
  ChatAsk,
  ChatChoice,
  ChatItemBody,
  PermissionAction,
  RequestState,
  TimelineItem,
} from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { toAnswer } from "./answer";
import { CardButton } from "./CardButton";
import s from "./Chat.module.css";
import { changeText, choiceLabel } from "./chatText";
import type { Feed } from "./feed";
import { QuestionForm } from "./QuestionForm";
import { asRpcError } from "./submission";
import { useConversation } from "./useFeed";
import { useStillness } from "./useStillness";

/** What the cards of an open task answer with. Without it a conversation is only read. */
export interface Answering {
  task: string;
  feed: Feed;
  /** Puts a text at the end of the draft and goes to the composer. */
  compose(text: string): void;
}
export const AnsweringContext = createContext<Answering | undefined>(undefined);

/** A button that was just drawn or moved takes no yes: the press was aimed at what stood there. */
const SETTLE_MS = 500;
/** Between two tries to read the row of an answered card, and as long as the wait grows. */
const READ_AGAIN_MS = 500;
const READ_AGAIN_MOST_MS = 5000;

export const TITLE: Record<PermissionAction, string> = {
  command: "명령을 실행하려고 합니다",
  files: "파일을 바꾸려고 합니다",
  access: "권한을 더 요청합니다",
  tool: "도구를 쓰려고 합니다",
};
const DONE: Record<ChatChoice, string> = {
  allowOnce: "허용함",
  allowChat: "이 대화에서 계속 허용함",
  refuse: "거절함",
  refuseAndStop: "거절함",
  accept: "답함",
};
const refuses = (choice: ChatChoice) => choice === "refuse" || choice === "refuseAndStop";

export function stateLine(state: RequestState) {
  switch (state.type) {
    case "open":
      return "답을 기다립니다";
    case "answering":
      return "답을 보내는 중…";
    case "answered":
      return state.answer.type === "choice" ? DONE[state.answer.choice] : "답함";
    case "gone":
      return "답하지 않고 끝난 요청입니다";
  }
}

/** Everything that is asked, unfolded. */
function Asked({ ask, form }: { ask: ChatAsk; form: boolean }) {
  if (ask.type === "question")
    return (
      <>
        {ask.asker && <p className={s.note}>{ask.asker}</p>}
        <div className={s.text}>{ask.text}</div>
        {!form && (
          <ul className={s.files}>
            {ask.fields.map((field, index) => (
              <li key={index}>{field.label || field.name}</li>
            ))}
          </ul>
        )}
      </>
    );
  return (
    <>
      <strong>{TITLE[ask.action]}</strong>
      <div className={s.code}>{ask.subject}</div>
      {ask.folder && <p className={s.note}>{ask.folder}</p>}
      {ask.reason && <div className={s.text}>{ask.reason}</div>}
      {ask.files.length > 0 && (
        <ul className={s.files}>
          {ask.files.map((file, index) => (
            <li key={index}>
              <span>
                {changeText(file.change)} {file.path}
              </span>
              {file.leftOut > 0 && <p className={s.note}>가운데 {Math.ceil(file.leftOut / 1024)}KB를 줄였습니다</p>}
              <div className={s.code}>{file.diff}</div>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

type Request = Extract<ChatItemBody, { kind: "request" }>;

/** The buttons of an open request. */
function Answers({
  item,
  body,
  chat,
  failure,
  onFailure,
}: {
  item: TimelineItem;
  body: Request;
  chat: Answering;
  failure?: RpcError;
  onFailure(error: RpcError | undefined): void;
}) {
  const { state } = useRpcSession();
  const respond = useRpcMutation("agents.respond");
  const [locked, setLocked] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const mounted = useRef(true);
  // Set when the daemon can be asked again; `wake` ends the wait between two rereads.
  const back = useRef(false);
  const wake = useRef<() => void>(undefined);
  const still = useStillness(box);
  const { shown } = item;
  const generation = useConversation(chat.feed, (now) => now.generation);
  // A stop is on its way: the daemon allows nothing.
  const stopping = useConversation(chat.feed, (now) => now.stopping !== null || now.interrupting) ?? false;
  const { reread } = chat.feed;

  // biome-ignore lint/correctness/useExhaustiveDependencies: Counted again when what is shown changes.
  useLayoutEffect(() => still.again(), [still, shown]);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    if (state !== "ready") return;
    back.current = true;
    wake.current?.();
  }, [state]);
  /**
   * Unlocks the card once its row has been read: the daemon puts a request back to open when the
   * tool did not take the answer. While nothing can be read the card stays locked.
   */
  const settle = async () => {
    for (let wait = READ_AGAIN_MS; mounted.current; ) {
      back.current = false;
      if (await reread(item.position)) break;
      if (!back.current)
        await new Promise<void>((done) => {
          wake.current = done;
          setTimeout(done, wait);
        });
      wait = back.current ? READ_AGAIN_MS : Math.min(wait * 2, READ_AGAIN_MOST_MS);
    }
    if (!mounted.current) return;
    still.again();
    setLocked(false);
  };

  const off = locked || state !== "ready" || generation === undefined || !shown;
  const press = async (answer: ChatAnswer, allows: boolean) => {
    if (off || generation === undefined || !shown || (allows && stopping)) return;
    if (allows) {
      const since = still.since(answer.type === "choice" ? answer.choice : "send");
      if (since === undefined || performance.now() - since < SETTLE_MS) return;
    }
    setLocked(true);
    onFailure(undefined);
    try {
      await respond.mutateAsync({
        id: chat.task,
        generation,
        request: body.id,
        shown,
        answer,
      });
    } catch (failed) {
      const error = asRpcError(failed);
      // A lost connection is no refusal: the window says it, and nothing would take these words back.
      if (error.code !== "connection_lost") onFailure(error);
    }
    await settle();
  };

  const key = `${body.id}:${shown}`;
  const button = (choice: ChatChoice) => (
    <CardButton
      key={`${key}:${choice}`}
      off={off || (stopping && !refuses(choice))}
      data-allow={refuses(choice) ? undefined : choice}
      onClick={() => void press({ type: "choice", choice }, !refuses(choice))}
    >
      {choiceLabel(choice)}
    </CardButton>
  );
  const { ask, complete } = body;
  const offered = complete ? body.answers : body.answers.filter(refuses);
  const invalid =
    failure?.code === "agents.answer_invalid" ? (failure.detail as { field?: string } | undefined)?.field : undefined;
  return (
    <div ref={box}>
      {!complete && <p className={s.note}>내용을 모두 보일 수 없어 거절만 할 수 있습니다.</p>}
      {complete && ask.type === "question" && ask.fields.length > 0 ? (
        <QuestionForm
          keep={`chat.form:${chat.task}:${body.id}`}
          fields={ask.fields}
          disabled={off || stopping}
          invalid={invalid}
          buttonKey={`${key}:send`}
          onSend={(values) => void press(toAnswer(ask.fields, values), true)}
        >
          {offered.map(button)}
        </QuestionForm>
      ) : (
        <div className={s.answers}>{offered.map(button)}</div>
      )}
    </div>
  );
}

/** An approval or a question, where it stands in the conversation. */
export function RequestCard({ item, body }: { item: TimelineItem; body: Request }): ReactNode {
  const chat = useContext(AnsweringContext);
  // Kept beside the buttons: it is still said when another window has answered since.
  const [failure, setFailure] = useKept<RpcError | undefined>(`chat.card:${chat?.task}:${body.id}`, undefined);
  const open = body.state.type === "open";
  const form = !!chat && open && body.complete && body.ask.type === "question" && body.ask.fields.length > 0;
  return (
    <>
      <Asked ask={body.ask} form={form} />
      <p className={s.note}>{stateLine(body.state)}</p>
      {open && chat && <Answers item={item} body={body} chat={chat} failure={failure} onFailure={setFailure} />}
      {failure && <p role="alert">{messageText(failure.code, failure.detail, failure.diagnosticId)}</p>}
    </>
  );
}

/** For an open request whose card cannot be drawn: what was asked is not on screen, so it can only be refused. */
export function RefuseOnly({ item, body }: { item: TimelineItem; body: Request }): ReactNode {
  const chat = useContext(AnsweringContext);
  const [failure, setFailure] = useKept<RpcError | undefined>(`chat.card:${chat?.task}:${body.id}`, undefined);
  if (!chat) return null;
  return (
    <>
      <Answers item={item} body={{ ...body, complete: false }} chat={chat} failure={failure} onFailure={setFailure} />
      {failure && <p role="alert">{messageText(failure.code, failure.detail, failure.diagnosticId)}</p>}
    </>
  );
}

import { createContext, type ReactNode, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useKept } from "../../../workbench/kept";
import { Answers, type CardAnswering, CardContext, type Request } from "./Answers";
import c from "./Card.module.css";
import { AskedContext } from "./CardButton";
import s from "./Chat.module.css";
import { cardTitle } from "./cardRules";
import { askerText } from "./chatText";
import type { Feed } from "./feed";
import { OpenedContext } from "./opened";
import { PermissionCard } from "./PermissionCard";
import { asRpcError } from "./submission";
import { useConversation } from "./useFeed";

/** What the cards of an open task answer with. Without it a conversation is only read. */
export interface Answering {
  task: string;
  feed: Feed;
  /** Puts a text at the end of the draft and goes to the composer. */
  compose(text: string): void;
}
export const AnsweringContext = createContext<Answering | undefined>(undefined);

/** Between two tries to read the row of an answered card, and as long as the wait grows. */
const READ_AGAIN_MS = 500;
const READ_AGAIN_MOST_MS = 5000;

/** An answer on its way. `item`: the row that was answered. `taken`: the daemon has it. */
interface Lock {
  item: TimelineItem;
  taken: boolean;
}

/** Sends the answers of an open card, one at a time. Gone with its lock once the request is not open. */
function Answerable({
  item,
  chat,
  failure,
  onFailure,
  children,
}: {
  item: TimelineItem;
  chat: Answering;
  failure?: RpcError;
  onFailure(error: RpcError | undefined): void;
  children: ReactNode;
}) {
  const { state } = useRpcSession();
  const respond = useRpcMutation("agents.respond");
  const [lock, setLock] = useState<Lock>();
  const mounted = useRef(true);
  // Set when the daemon can be asked again; `wake` ends the wait between two rereads.
  const back = useRef(false);
  const wake = useRef<() => void>(undefined);
  const generation = useConversation(chat.feed, (now) => now.generation);
  const stopping = useConversation(chat.feed, (now) => now.stopping !== null || now.interrupting) ?? false;
  const { reread } = chat.feed;

  // Still open with another content: its row came by itself.
  if (lock?.taken && lock.item !== item) setLock(undefined);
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
  };
  const off = !!lock || state !== "ready" || generation === undefined;
  const send: CardAnswering["answer"] = async (asked, answer) => {
    if (off || generation === undefined) return;
    // Another press may have locked the card by the time this one is settled.
    const unlock = () => setLock((now) => (now?.item === item ? undefined : now));
    setLock({ item, taken: false });
    onFailure(undefined);
    try {
      await respond.mutateAsync({ id: chat.task, generation, ...asked, answer });
      setLock((now) => now && { ...now, taken: true });
    } catch (failed) {
      const error = asRpcError(failed);
      // A lost connection is no refusal: the window says it, and nothing would take these words back.
      if (error.code !== "connection_lost") onFailure(error);
    }
    await settle();
    unlock();
  };
  const invalid =
    failure?.code === "agents.answer_invalid" ? (failure.detail as { field?: string } | undefined)?.field : undefined;
  const card: CardAnswering = { locked: !!lock, off, stopping, invalid, answer: send };
  return <CardContext.Provider value={card}>{children}</CardContext.Provider>;
}

/**
 * What a card draws of one content. A focus in it, on a button or in a field, goes to the row when it
 * goes: the keys stay in the list.
 */
function Content({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current!;
    // Runs while the old content is still in the document.
    return () => {
      if (el.contains(document.activeElement)) el.closest<HTMLElement>("[data-row]")?.focus();
    };
  }, []);
  return <div ref={box}>{children}</div>;
}

/** What a card has whatever it shows: the answers it can send, and what became of the last one. */
function Card({ item, body, children }: { item: TimelineItem; body: Request; children: ReactNode }) {
  const chat = useContext(AnsweringContext);
  const opened = useContext(OpenedContext);
  // Kept beside the buttons: it is still said when another window has answered since.
  const [failure, setFailure] = useKept<RpcError | undefined>(`chat.card:${chat?.task}:${body.id}`, undefined);
  const { type } = body.state;
  const over = type === "answered" || type === "gone";
  const { position } = item;
  useEffect(() => {
    // What was written into its form.
    if (over) for (const key of [...opened.keys()]) if (key.startsWith(`${position}:`)) opened.delete(key);
  }, [over, opened, position]);
  const elsewhere = failure?.code === "agents.request_closed" && (type === "answering" || type === "answered");
  return (
    <div className={c.card} data-request={body.id}>
      {body.requester && (
        <p>
          요청한 하위 작업 · <bdi>{body.requester}</bdi>
        </p>
      )}
      {chat && type === "open" ? (
        <Answerable item={item} chat={chat} failure={failure} onFailure={setFailure}>
          {children}
        </Answerable>
      ) : (
        children
      )}
      {failure && (
        <p role="alert">
          {elsewhere ? "다른 창에서 이미 답했습니다" : messageText(failure.code, failure.detail, failure.diagnosticId)}
        </p>
      )}
    </div>
  );
}

function QuestionCard({ item, body }: { item: TimelineItem; body: Request }) {
  const id = useContext(AskedContext);
  if (body.ask.type !== "question") return null;
  const { asker, text } = body.ask;
  return (
    <>
      <h3 id={`${id}title`}>{cardTitle(body, undefined)}</h3>
      {asker && <p className={s.note}>{askerText(asker)}</p>}
      {text && (
        <div id={`${id}what`} className={s.text}>
          {text}
        </div>
      )}
      <Answers item={item} body={body} />
    </>
  );
}

/** An approval or a question, where it stands in the conversation. */
export function RequestCard({ feed, item, body }: { feed: Feed; item: TimelineItem; body: Request }): ReactNode {
  return (
    <Card item={item} body={body}>
      {/* With another content nothing of the former stays: no button under a finger, no focus, nothing unfolded. */}
      <Content key={`${body.id}:${item.shown}`}>
        {body.ask.type === "permission" ? (
          <PermissionCard feed={feed} position={item.position} />
        ) : (
          <QuestionCard item={item} body={body} />
        )}
      </Content>
    </Card>
  );
}

/** For an open request whose card cannot be drawn: what was asked is not on screen, so it can only be refused. */
export function RefuseOnly({ item, body }: { item: TimelineItem; body: Request }): ReactNode {
  const chat = useContext(AnsweringContext);
  if (!chat) return null;
  return (
    <Card item={item} body={body}>
      <Answers key={`${body.id}:${item.shown}`} item={item} body={{ ...body, complete: false }} />
    </Card>
  );
}

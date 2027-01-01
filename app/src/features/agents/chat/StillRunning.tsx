import { type ReactNode, useContext, useEffect, useLayoutEffect, useReducer, useRef } from "react";
import type { RpcError } from "../../../rpc/client";
import type { ChatWork } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { OpenedContext, useOpened } from "./opened";
import q from "./Queue.module.css";
import { Fold } from "./rows/Fold";
import { commandLine, firstLine } from "./rows/summary";
import { asRpcError } from "./submission";
import { useConversation } from "./useFeed";

/** Not every tool can end one piece of its work: this long it is waited for. */
const WAIT_MS = 10_000;
/** Rows begin with their position, so these are nobody else's. */
const FOLD = "work";
const PRESSED = "work:";

/** One piece of work, and the way to end it. */
function Work({ feed, work: { id, command, canCancel } }: { feed: Feed; work: ChatWork }) {
  const generation = useConversation(feed, (now) => now.generation);
  const interrupt = useRpcMutation("agents.interrupt");
  const { state } = useRpcSession();
  // Kept like a fold: this line is not drawn while the list is folded.
  const [pressed, setPressed] = useOpened<{ at: number; failure?: RpcError } | undefined>(PRESSED + id, undefined);
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const left = pressed && !pressed.failure ? pressed.at + WAIT_MS - Date.now() : 0;
  const ending = left > 0;
  useEffect(() => {
    if (!ending) return;
    const timer = setTimeout(redraw, left);
    return () => clearTimeout(timer);
  }, [ending, left]);
  const item = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    const el = item.current;
    // Of several this one has ended. After the last one the list has given the focus away before.
    return () => {
      if (el?.contains(document.activeElement))
        el.closest("section")?.querySelector<HTMLElement>("[aria-expanded]")?.focus();
    };
  }, []);
  const off = canCancel === false || ending || state !== "ready" || generation === undefined;
  const end = () => {
    if (off) return;
    const at = Date.now();
    setPressed({ at });
    interrupt
      .mutateAsync({ id: feed.id, generation, what: { type: "work", work: id } })
      .catch((error) => setPressed({ at, failure: asRpcError(error) }));
  };
  return (
    <li ref={item}>
      <div className={s.line}>
        <span className={s.running} title={command}>
          {firstLine(commandLine(command))}
        </span>
        {/* Not `disabled`, which takes the focus away. */}
        {canCancel === false ? (
          <small>개별 중단 미지원</small>
        ) : (
          <Button size="sm" aria-disabled={off || undefined} onClick={end}>
            {ending ? "끝내는 중…" : canCancel ? "하위 작업 중단" : "끝내기"}
          </Button>
        )}
      </div>
      {pressed?.failure && (
        <p role="alert">{messageText(pressed.failure.code, pressed.failure.detail, pressed.failure.diagnosticId)}</p>
      )}
      {pressed && !pressed.failure && !ending && (
        <p role="status" className={s.note}>
          도구가 이 작업을 끝내지 않았습니다. [세션 끝내기]를 누르면 함께 끝낼 수 있습니다.
        </p>
      )}
    </li>
  );
}

function List({ feed, tool, work }: { feed: Feed; tool: string; work: ChatWork[] }) {
  const turn = useConversation(feed, (now) => now.turn);
  const section = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const el = section.current;
    // Runs while the list is still in the document, when the last piece of work has ended.
    return () => {
      if (!el?.contains(document.activeElement)) return;
      const chat = el.closest("[data-chat]");
      const next =
        chat?.querySelector<HTMLElement>("[aria-label='에이전트에게 보낼 지시']") ??
        chat?.querySelector<HTMLElement>("[role='log']");
      next?.focus();
    };
  }, []);
  return (
    <section ref={section} className={q.queue} data-queue aria-label={`도구가 띄운 작업 · ${tool}`}>
      <Fold keep={FOLD} first={!turn} head={<span className={s.main}>도구가 띄운 작업 {work.length}개</span>}>
        {() => (
          <ul>
            {work.map((each) => (
              <Work key={each.id} feed={feed} work={each} />
            ))}
          </ul>
        )}
      </Fold>
    </section>
  );
}

/** What the tool started and what goes on by itself, also after the answer. */
export function StillRunning({ feed, tool }: { feed: Feed; tool: string }): ReactNode {
  const work = useConversation(feed, (now) => now.work);
  const opened = useContext(OpenedContext);
  // What was pressed is about this work: the next one begins anew.
  useEffect(() => {
    // Not known yet, which is not the same as none.
    if (work === undefined) return;
    if (!work?.length) opened.delete(FOLD);
    const kept = new Set(work?.map(({ id }) => PRESSED + id));
    for (const key of opened.keys()) if (key.startsWith(PRESSED) && !kept.has(key)) opened.delete(key);
  }, [work, opened]);
  return work?.length ? <List feed={feed} tool={tool} work={work} /> : null;
}

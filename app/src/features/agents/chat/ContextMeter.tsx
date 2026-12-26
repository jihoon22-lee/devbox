import { replaceEqualDeep } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import type { AgentTask } from "../model";
import { AskDialog } from "./AskDialog";
import s from "./Chat.module.css";
import { compactBlocked, tokensText } from "./contextView";
import type { Feed } from "./feed";
import { useAskFirst } from "./useAskFirst";
import { useConversation } from "./useFeed";
import { ignoreHeld, useHeadSaid } from "./useHeadSaid";

/** The same object while what is drawn is the same. */
function useContextPart(feed: Feed) {
  const held = useRef<ReturnType<typeof part>>(undefined);
  const part = (chat: NonNullable<ReturnType<Feed["conversation"]>>) => ({
    used: chat.context?.used ?? null,
    size: chat.context?.size ?? null,
    hidden: chat.process === "unknown",
    compact: chat.features.compact && chat.process === "on",
    blocked: compactBlocked(chat),
    generation: chat.generation,
    turn: chat.turn?.id,
  });
  return useConversation(feed, (chat) => {
    held.current = replaceEqualDeep(held.current, part(chat));
    return held.current;
  });
}

/** How full the context is, as far as the tool told. A bar only where the limit is known. */
function Meter({ used, size }: { used: number | null; size: number | null }) {
  if (used === null) return <span>문맥: 다음 답변 뒤 표시</span>;
  if (!size) return <span>{`문맥 ${tokensText(used)}`}</span>;
  const all = `문맥 ${size.toLocaleString("ko-KR")} 토큰 가운데 ${used.toLocaleString("ko-KR")}`;
  return (
    <span
      role="meter"
      aria-label="문맥"
      aria-valuemin={0}
      aria-valuemax={size}
      aria-valuenow={Math.min(used, size)}
      aria-valuetext={all}
      title={all}
      className={s.meter}
    >
      <span>{`문맥 ${tokensText(used)} / ${tokensText(size)}`}</span>
      <span className={s.bar}>
        <span data-fill style={{ width: `${Math.min(100, (used / size) * 100)}%` }} />
      </span>
    </span>
  );
}

/** The context of a conversation, and the way to have the tool compact it. */
export function ContextMeter({ feed, task }: { feed: Feed; task: AgentTask }): ReactNode {
  const view = useContextPart(feed);
  const { state } = useRpcSession();
  const { mutateAsync } = useRpcMutation("agents.compact");
  const ask = useAskFirst();
  /** From the press until the state after the answer is read. */
  const [waiting, setWaiting] = useState(false);
  const said = useHeadSaid(view?.blocked, view?.turn);
  /** The generation drawn when the question was opened. */
  const [asked, setAsked] = useState<number>();
  const [expanded, setExpanded] = useState(false);
  const folded = state === "ready" && view?.compact && !!view.blocked && !waiting;
  if (expanded && !folded) setExpanded(false);
  if (!view || view.hidden || task.state === "closed") return null;
  const off = !!view.blocked || waiting || state !== "ready";
  const press = () => {
    if (waiting || state !== "ready") return;
    if (view.blocked) said.tell();
    else setAsked(view.generation);
  };
  const compact = (generation: number) => {
    setAsked(undefined);
    setWaiting(true);
    const sent = said.attempt(async () => {
      const done = await ask.run("문맥 압축", () => mutateAsync({ id: task.id, generation }));
      if (!done) return;
      // Done only says that it was asked: the state tells that it runs.
      await feed.restate();
    });
    void sent.finally(() => setWaiting(false));
  };
  const meter = <Meter used={view.used} size={view.size} />;
  return (
    <div className={s.headPart}>
      <div className={s.headLine}>
        {folded ? (
          <Button
            size="sm"
            variant="ghost"
            aria-expanded={expanded}
            onKeyDown={ignoreHeld}
            onClick={() => setExpanded(!expanded)}
          >
            {meter}
            <ChevronDown size={14} aria-hidden="true" />
          </Button>
        ) : (
          meter
        )}
        {view.compact && (waiting || (state === "ready" && (!folded || expanded))) && (
          <Button size="sm" variant="ghost" aria-disabled={off || undefined} onKeyDown={ignoreHeld} onClick={press}>
            {waiting ? "문맥 압축하는 중…" : "문맥 압축"}
          </Button>
        )}
      </div>
      {view.compact && (
        <p role="status" className={s.said}>
          {said.text}
        </p>
      )}
      {ask.dialogs}
      {asked !== undefined && (
        <AskDialog
          title="문맥을 압축할까요?"
          description="도구가 지금까지의 내용을 요약으로 바꿉니다. 자세한 내용은 도구가 잊을 수 있습니다. Devbox의 대화 기록은 그대로 남습니다."
          yes={[{ key: "compact", label: "문맥 압축", variant: "primary", press: () => compact(asked) }]}
          round={1}
          busy={false}
          onCancel={() => setAsked(undefined)}
        />
      )}
    </div>
  );
}

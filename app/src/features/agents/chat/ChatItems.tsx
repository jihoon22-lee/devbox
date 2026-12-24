import { useCallback, useLayoutEffect, useReducer, useRef, useState } from "react";
import { Button } from "../../../ui";
import { QueryError } from "../detail/QueryError";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { ItemView } from "./ItemView";
import { type Answering, AnsweringContext } from "./RequestCard";
import { useConversation, useEdges, useFeedStatus, useLastAnswer, usePositions } from "./useFeed";

/** The reader is at the end within this. */
const END = 24;

/**
 * A conversation with what its list keeps. `load` takes the reader to a row that may be far, so it
 * lets go of the end: the rows it reads are not trimmed away again.
 */
export function useListedChat(feed: Feed) {
  const following = useRef(true);
  const load = useCallback(
    (position: number) => {
      following.current = false;
      feed.place(position);
      return feed.show(position);
    },
    [feed],
  );
  /** The row the list is to go to. A new object for each press. */
  const [wanted, setWanted] = useState<{ position: number }>();
  const show = useCallback(
    async (position: number) => {
      if (await load(position)) setWanted({ position });
    },
    [load],
  );
  return { feed, following, wanted, load, show };
}

/**
 * The rows of a conversation, in a list that follows its end while the reader is there, keeps the
 * line being read where it is, and waits at a request that wants an answer.
 */
export function ChatItems({
  chat: { feed, following, wanted },
  workdir,
  answering,
}: {
  chat: ReturnType<typeof useListedChat>;
  workdir: string;
  /** Without it the requests are only read. */
  answering?: Answering;
}) {
  const box = useRef<HTMLDivElement>(null);
  /** The first row on screen and how far below the top of the list it is. */
  const anchor = useRef<{ position: string; offset: number }>(undefined);
  /** Where the list put itself, so that its own scroll is not taken for the reader's. */
  const own = useRef<number>(undefined);
  /** The reader pressed the heading of a fold, whose height has yet to change. */
  const folding = useRef(false);
  /** The last `wanted` the list went to. */
  const went = useRef<object>(undefined);

  const positions = usePositions(feed);
  const { older, newer } = useEdges(feed);
  const { loading, error } = useFeedStatus(feed);
  const lastAnswer = useLastAnswer(feed);
  // What stands around the list changes with the conversation and takes of its height.
  useConversation(feed);
  /** A row that was drawn again by itself: the list keeps its place then as well. */
  const [, drawn] = useReducer((count: number) => count + 1, 0);

  const rows = () => [...(box.current?.querySelectorAll<HTMLElement>("[data-position]") ?? [])];
  const below = (el: HTMLElement) => el.scrollHeight - el.clientHeight - el.scrollTop;
  const remember = (el: HTMLElement) => {
    const first = rows().find((row) => row.offsetTop + row.offsetHeight > el.scrollTop);
    anchor.current = first && { position: first.dataset.position!, offset: first.offsetTop - el.scrollTop };
    if (following.current && below(el) <= END) feed.place("end");
    else if (anchor.current) feed.place(Number(anchor.current.position));
  };
  const move = (el: HTMLElement, top: number) => {
    if (Math.abs(el.scrollTop - top) < 1) return;
    el.scrollTop = top;
    own.current = el.scrollTop;
  };

  // Every render: rows came, went or grew, or what stands around the list took some of its height.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // The end is followed only while it is held.
    if (feed.edges().newer) following.current = false;
    const held = anchor.current;
    const row = held && rows().find((candidate) => candidate.dataset.position === held.position);
    if (row) move(el, row.offsetTop - held.offset);
    if (following.current) {
      const end = el.scrollHeight - el.clientHeight;
      // The oldest open request that was not read past.
      const card = rows().find((each) => each.dataset.card && each.offsetTop + each.offsetHeight > el.scrollTop);
      if (!card) move(el, end);
      else if (card.offsetTop + card.offsetHeight > el.scrollTop + el.clientHeight)
        move(el, Math.max(el.scrollTop, Math.min(end, card.offsetTop)));
    }
    const target = wanted !== went.current && rows().find((each) => each.dataset.position === String(wanted?.position));
    if (target) {
      went.current = wanted;
      move(el, target.offsetTop);
      following.current = below(el) <= END;
    }
    remember(el);
  });

  return (
    <div className={s.items}>
      <QueryError query={{ error, refetch: async () => feed.retry() }} />
      <div
        ref={box}
        className={s.log}
        role="log"
        aria-label="대화"
        aria-live="off"
        onScroll={(event) => {
          const el = event.currentTarget;
          if (el.scrollTop !== own.current) following.current = below(el) <= END && !feed.edges().newer;
          own.current = undefined;
          remember(el);
        }}
        onClickCapture={(event) => {
          if (!(event.target as Element).closest("summary")) return;
          folding.current = true;
          // Nothing may move between the press and the change of height.
          following.current = false;
        }}
        // A fold changes the height without a scroll: where the reader is by then decides.
        onToggle={(event) => {
          // A fold that is open from the start toggles as well, by nobody's act.
          if (!folding.current) return;
          folding.current = false;
          following.current = below(event.currentTarget) <= END && !feed.edges().newer;
          remember(event.currentTarget);
        }}
      >
        {older && (
          <div>
            <Button size="sm" onClick={feed.loadOlder}>
              앞 내용 더 보기
            </Button>
          </div>
        )}
        {loading && <p className={s.note}>대화를 불러오는 중…</p>}
        {!loading && !error && positions.length === 0 && <p className={s.note}>아직 주고받은 내용이 없습니다</p>}
        <AnsweringContext.Provider value={answering}>
          {positions.map((position) => (
            <ItemView
              key={position}
              feed={feed}
              position={position}
              workdir={workdir}
              asks={position === lastAnswer}
              drawn={drawn}
            />
          ))}
        </AnsweringContext.Provider>
        {newer && (
          <div>
            <Button size="sm" onClick={feed.loadNewer}>
              뒤 내용 더 보기
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

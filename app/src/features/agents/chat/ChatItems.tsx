import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { TimelineItem } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { QueryError } from "../detail/QueryError";
import s from "./Chat.module.css";
import { ItemView } from "./ItemView";
import { type Answering, AnsweringContext } from "./RequestCard";
import { type ChatView, useChat } from "./useChat";

/** What a row gets from the list. */
export interface ListPlace {
  readonly movedAt: { readonly current: number };
}

/** The reader is at the end within this. */
const END = 24;

/**
 * A conversation with what its list keeps. `load` takes the reader to an older row, so it lets go
 * of the end: the rows it reads are not trimmed away again.
 */
export function useListedChat(id: string) {
  const atEnd = useRef(true);
  const following = useRef(true);
  const view = useChat(id, atEnd);
  const read = view.load;
  const load = useCallback(
    (position: number) => {
      following.current = false;
      atEnd.current = false;
      return read(position);
    },
    [read],
  );
  /** The row the list is to go to. A new object for each press. */
  const [wanted, setWanted] = useState<{ position: number }>();
  const show = useCallback(
    async (position: number) => {
      if (await load(position)) setWanted({ position });
    },
    [load],
  );
  return { view: { ...view, load } satisfies ChatView, atEnd, following, wanted, show };
}

/** A request that wants an answer, or whose answer is on its way. */
function waits({ body }: TimelineItem) {
  return body.kind === "request" && (body.state.type === "open" || body.state.type === "answering");
}

/**
 * The rows of a conversation, in a list that follows its end while the reader is there, keeps the
 * line being read where it is, and waits at a request that wants an answer.
 */
export function ChatItems({
  chat: { view, atEnd, following, wanted },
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
  const movedAt = useRef(0);
  /** The reader pressed the heading of a fold, whose height has yet to change. */
  const folding = useRef(false);
  /** Where each card stands below the top of the list. */
  const cards = useRef(new Map<string, number>());
  /** The last `wanted` the list went to. */
  const went = useRef<object>(undefined);
  const [place] = useState<ListPlace>(() => ({ movedAt }));

  const rows = () => [...(box.current?.querySelectorAll<HTMLElement>("[data-position]") ?? [])];
  const below = (el: HTMLElement) => el.scrollHeight - el.clientHeight - el.scrollTop;
  const places = (el: HTMLElement) =>
    new Map(rows().flatMap((row) => (row.dataset.card ? [[row.dataset.position!, row.offsetTop - el.scrollTop]] : [])));
  const remember = (el: HTMLElement) => {
    cards.current = places(el);
    const first = rows().find((row) => row.offsetTop + row.offsetHeight > el.scrollTop);
    anchor.current = first && { position: first.dataset.position!, offset: first.offsetTop - el.scrollTop };
    atEnd.current = following.current && below(el) <= END;
  };
  const move = (el: HTMLElement, top: number) => {
    if (Math.abs(el.scrollTop - top) < 1) return;
    el.scrollTop = top;
    own.current = el.scrollTop;
    movedAt.current = performance.now();
  };

  // Every render: rows came, went or grew, or what stands around the list took some of its height.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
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
    // A card may also move without a scroll, as when the one above it is answered.
    for (const [position, top] of places(el))
      if (Math.abs(top - (cards.current.get(position) ?? top)) >= 1) movedAt.current = performance.now();
    remember(el);
  });

  const { items, error, loading } = view;
  const lastAnswer = items.findLast((item) => item.body.kind === "answer")?.position;
  return (
    <div className={s.items}>
      <QueryError query={{ error, refetch: async () => view.retry() }} />
      <div
        ref={box}
        className={s.log}
        role="log"
        aria-label="대화"
        aria-live="off"
        onScroll={(event) => {
          const el = event.currentTarget;
          if (el.scrollTop !== own.current) following.current = below(el) <= END;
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
          following.current = below(event.currentTarget) <= END;
          remember(event.currentTarget);
        }}
      >
        {view.hasOlder && (
          <div>
            <Button size="sm" onClick={view.loadOlder}>
              앞 내용 더 보기
            </Button>
          </div>
        )}
        {loading && <p className={s.note}>대화를 불러오는 중…</p>}
        {!loading && !error && items.length === 0 && <p className={s.note}>아직 주고받은 내용이 없습니다</p>}
        <AnsweringContext.Provider value={answering}>
          {items.map((item) => (
            <div
              key={item.position}
              className={s.row}
              data-position={item.position}
              data-card={waits(item) || undefined}
              // Takes the focus of a button that goes away.
              tabIndex={item.body.kind === "request" ? -1 : undefined}
            >
              <ItemView item={item} workdir={workdir} place={place} asks={item.position === lastAnswer} />
            </div>
          ))}
        </AnsweringContext.Provider>
      </div>
    </div>
  );
}

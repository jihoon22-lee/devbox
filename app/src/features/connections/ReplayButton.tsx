import { createContext, lazy, memo, type ReactNode, Suspense, useContext, useState } from "react";
import type { ReplayTurn, TimelineItem } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import type { Feed } from "../agents/chat/feed";
import { useConversation, useOpenRows, useRow } from "../agents/chat/useFeed";
import s from "./Replay.module.css";

type Choice = { query: ReplayTurn; source: TimelineItem; session: number };
const Presenter = createContext<((choice: Choice) => void) | undefined>(undefined);
const Player = lazy(() =>
  import("./ReplayPanel").catch(() => ({
    default: () => <p role="alert">재생 화면을 불러오지 못했습니다. 앱을 다시 열어 주세요.</p>,
  })),
);

function current(feed: Feed, { query, source }: Choice) {
  const chat = feed.conversation();
  return (
    chat?.id === query.id &&
    chat.generation === query.generation &&
    chat.turn?.id !== query.turn &&
    feed.row(query.position) === source &&
    !feed.open().some((at) => feed.row(at)?.turn === query.turn)
  );
}

function Selected({ feed, choice }: { feed: Feed; choice: Choice }) {
  const { client, state } = useRpcSession();
  const { query, session } = choice;
  const row = useRow(feed, query.position);
  const generation = useConversation(feed, (chat) => (chat.turn?.id === query.turn ? undefined : chat.generation));
  const open = useOpenRows(feed);
  const valid = () => client.state === "ready" && client.welcomeCount === session && current(feed, choice);
  if (
    state !== "ready" ||
    row !== choice.source ||
    generation !== query.generation ||
    open.some((at) => feed.row(at)?.turn === query.turn) ||
    !valid()
  ) {
    return <p role="alert">연결이나 대화 기록이 바뀌었습니다. 창을 닫고 다시 선택해 주세요.</p>;
  }
  return (
    <Suspense fallback={<p role="status">재생 화면을 여는 중…</p>}>
      <Player query={query} valid={valid} />
    </Suspense>
  );
}

// The playback timer and the dialog live outside the virtual rows. A scroll
// cannot move their keyboard focus to the log or recreate the query.
export function ReplayHost({ feed, children }: { feed: Feed; children: ReactNode }) {
  const [choice, pick] = useState<Choice>();
  const close = () => {
    if (!composing()) pick(undefined);
  };
  return (
    <>
      <Presenter.Provider value={pick}>{children}</Presenter.Provider>
      {choice && (
        <Dialog
          open
          title="AG-UI 재생"
          width={640}
          description="이 PC에서만 재생합니다. 도구는 실행하지 않고 결과만 요약해 보여 줍니다."
          onOpenChange={(open) => {
            if (!open) close();
          }}
          footer={<Button onClick={close}>닫기</Button>}
        >
          <Selected feed={feed} choice={choice} />
        </Dialog>
      )}
    </>
  );
}

function Entry({ feed, item, turn }: { feed: Feed; item: TimelineItem; turn: string }) {
  const choose = useContext(Presenter);
  const { client, state } = useRpcSession();
  const generation = useConversation(feed, (chat) =>
    chat.id === feed.id && chat.turn?.id !== turn ? chat.generation : undefined,
  );
  const open = useOpenRows(feed);
  if (!choose || generation === undefined || open.some((at) => feed.row(at)?.turn === turn)) return null;
  const play = () => {
    const query = { id: feed.id, generation, turn, position: item.position };
    const choice = { query, source: item, session: client.welcomeCount };
    if (!composing() && client.state === "ready" && current(feed, choice)) choose(choice);
  };
  return (
    <div className={s.entry}>
      <Button
        size="sm"
        disabled={state !== "ready"}
        onClick={play}
        aria-haspopup="dialog"
        title={item.body.kind === "user" ? "이 지시가 속한 회차 재생" : "이 답변이 속한 회차 재생"}
      >
        AG-UI 재생
      </Button>
    </div>
  );
}

export const ReplayButton = memo(function ReplayButton({ feed, item }: { feed: Feed; item: TimelineItem }) {
  if (!item.turn || item.open || item.afterPart !== undefined) return null;
  if (item.body.kind !== "user" && (item.body.kind !== "answer" || !item.body.text.trim())) return null;
  return <Entry feed={feed} item={item} turn={item.turn} />;
});

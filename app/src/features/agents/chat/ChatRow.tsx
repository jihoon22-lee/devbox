import { createContext, memo, type ReactNode, useContext, useId } from "react";
import type { ChatItemBody, TimelineItem } from "../../../rpc/gen/rpc";
import { Button, useToasts } from "../../../ui";
import { ReplayButton } from "../../connections/ReplayButton";
import { answerParcel, sendToNote } from "../../notes/sendToNote";
import { CollectButton } from "../context/ContextButton";
import { capture } from "../context/sources";
import { SurfaceButton } from "../structured/SurfaceButton";
import { AskedContext, askedBy } from "./CardButton";
import s from "./Chat.module.css";
import actions from "./ChatRowActions.module.css";
import { pictureAdvice, rowName } from "./chatText";
import { rowText } from "./copy";
import type { Feed } from "./feed";
import { ItemView, isBlank } from "./ItemView";
import { Copy } from "./markdown/CodeBlock";
import { Images } from "./parts/ImageView";
import { RefuseOnly, RequestCard } from "./RequestCard";
import { RowBoundary } from "./RowBoundary";
import { shown } from "./unseen";
import { useAwaits, useConversation, useIsLastAnswer, usePictureTurn, useRow } from "./useFeed";

/** What the rows of one list have in common. */
export const RowsContext = createContext<{
  id: string;
  title: string;
  workdir: string;
  tool: string;
  projectId?: string;
}>({ id: "", title: "", workdir: "", tool: "" });

function below(item: TimelineItem): ReactNode {
  const { body } = item;
  return body.kind === "request" && body.state.type === "open" && <RefuseOnly item={item} body={body} />;
}

function PictureWarning({ feed, turn, tool }: { feed: Feed; turn: string | null; tool: string }) {
  const images = usePictureTurn(feed, turn);
  const kind = useConversation(feed, (chat) => chat.tool);
  return images && kind && kind !== "claude" ? (
    <p className={s.note}>
      그림 때문이라면 그림이 {shown(tool)}의 기록에 남아 다음 지시도 거절될 수 있습니다.{" "}
      {pictureAdvice("그때는 새 대화로 이어 가세요.")}
    </p>
  ) : null;
}

/** Our own words: nobody needs a copy of them. */
const OURS: ReadonlySet<ChatItemBody["kind"]> = new Set(["compaction", "hidden", "notice"]);
const copyFailed = () => useToasts.getState().push({ tone: "warn", title: "클립보드에 복사하지 못했습니다" });

function completedResult(item: TimelineItem) {
  if (item.open || item.afterPart !== undefined) return;
  const { body } = item;
  if (body.kind === "answer") return body.text;
  if (body.kind === "tool" && body.status === "done" && !body.output.leftOut) return body.output.text;
}

/**
 * One row of the list. It reads its own row only and is drawn again only when that changes.
 * `height`: the one it had before, used while a long text is read for the first time.
 */
export const ChatRow = memo(
  function ChatRow({ feed, position, height }: { feed: Feed; position: number; height?: number }): ReactNode {
    const item = useRow(feed, position);
    const asks = useIsLastAnswer(feed, position);
    const awaits = useAwaits(feed, position);
    const task = useContext(RowsContext);
    const { workdir, tool } = task;
    const id = useId();
    if (!item) return null;
    const result = completedResult(item);
    const whole = () => rowText(item.body, true, feed.row(position - 1)?.body);
    return (
      // Takes the focus of a button that goes away, and of a jump to the row.
      <article
        className={s.row}
        // The list still finds it, without a height.
        hidden={isBlank(item)}
        data-row={position}
        data-user={item.body.kind === "user" || undefined}
        data-card={item.body.kind === "request" ? (item.open ? "waiting" : "over") : undefined}
        aria-label={rowName(item.body, tool, item.byParent)}
        aria-describedby={item.body.kind === "request" ? askedBy(id) : undefined}
        tabIndex={-1}
      >
        {result && (
          <SurfaceButton
            text={result}
            destination={() => {
              const conversation = feed.conversation();
              if (!conversation || conversation.id !== feed.id) return undefined;
              return { id: feed.id, generation: conversation.generation, workdir };
            }}
          />
        )}
        {/* What a selection takes from the row. */}
        <div data-row-text>
          <AskedContext.Provider value={id}>
            <RowBoundary body={item.body} below={below(item)}>
              {item.body.kind === "request" ? (
                <RequestCard feed={feed} item={item} body={item.body} />
              ) : (
                <ItemView item={item} workdir={workdir} asks={asks} awaits={awaits} height={height} />
              )}
              {item.body.kind === "user" && <Images task={feed.id} images={item.body.images} />}
              {item.body.kind === "notice" && item.body.code === "turnFailed" && (
                <PictureWarning feed={feed} turn={item.turn} tool={tool} />
              )}
            </RowBoundary>
          </AskedContext.Provider>
        </div>
        {!OURS.has(item.body.kind) && (
          <div className={actions.copy}>
            <Copy text={whole} onFail={copyFailed} />
            {item.body.kind === "answer" && !item.open && (
              <CollectButton
                read={(client) => {
                  const text = whole();
                  return capture(client, {
                    kind: "answer",
                    target: feed.id,
                    task: feed.id,
                    projectId: task.projectId,
                    position,
                    turn: item.turn ?? undefined,
                    start: 1,
                    end: text.split("\n").length,
                    excerpt: text,
                  });
                }}
              />
            )}
            {item.body.kind === "answer" && !item.open && (
              <Button size="sm" onClick={() => sendToNote(answerParcel(task, whole()))}>
                노트로 보내기
              </Button>
            )}
            <ReplayButton feed={feed} item={item} />
          </div>
        )}
      </article>
    );
  },
  // The list learns the height from what is drawn: a new one is no reason to draw again.
  (before, after) => before.feed === after.feed && before.position === after.position,
);

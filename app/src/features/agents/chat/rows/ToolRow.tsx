import { type ReactNode, useContext } from "react";
import type { ChatItemBody, TimelineItem } from "../../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../../rpc/query";
import { mainWindow } from "../../../../shell/mainWindow";
import { Button } from "../../../../ui";
import { openTarget } from "../../../../workbench/open";
import { ownCall } from "../../delegation/childText";
import { useChildren } from "../../delegation/useChildren";
import s from "../Chat.module.css";
import type { Feed } from "../feed";
import { Markdown } from "../markdown/Markdown";
import { AnsweringContext } from "../RequestCard";
import { usePressPath } from "../taskFiles";
import { useConversation } from "../useFeed";
import { Fold, ShortPath, Status } from "./Fold";
import { LeftOut, Output, TextHead } from "./Output";
import { firstLine, indented, runOf, startsOpen, subjectOf, toolName } from "./summary";

type Tool = Extract<ChatItemBody, { kind: "tool" }>;

function Subject({ input }: { input: string }) {
  const subject = subjectOf(input);
  if (!subject) return null;
  const isPath = subject.name === "file_path" || subject.name === "path";
  return isPath ? <ShortPath path={subject.text} /> : <span className={s.about}>{firstLine(subject.text)}</span>;
}

/** What a tool says to its own command: the answer that was asked for. */
function Said({ item: { position, open }, output }: { item: TimelineItem; output: Tool["output"] }) {
  const onPath = usePressPath();
  if (!output.text && !output.leftOut) return <p className={s.note}>출력이 없습니다</p>;
  return (
    <>
      <TextHead label="출력" copy={output.text} />
      <LeftOut bytes={output.leftOut} />
      <Markdown text={output.text} open={open} keep={`${position}:output`} onPath={onPath} />
    </>
  );
}

function OwnTitle({ feed, item }: { feed: Feed; item: TimelineItem }) {
  const delegates = !!useConversation(feed, (chat) => chat.delegates);
  const children = useChildren(feed.id, delegates);
  const start = item.body.kind === "tool" && item.body.name === "start_child";
  const pairs = useRpcQuery("agents.delegation", { id: feed.id }, { enabled: delegates && start }).data?.pairs;
  return <span className={s.main}>{ownCall(item, children, pairs)}</span>;
}
export function ToolRow({ item, body }: { item: TimelineItem; body: Tool }): ReactNode {
  const { name, input, output, status } = body;
  const run = runOf(body);
  const chat = useContext(AnsweringContext);
  const own = ownCall(item);
  return (
    <Fold
      keep={`${item.position}:tool`}
      first={startsOpen(body)}
      head={
        <>
          {own && chat ? (
            <OwnTitle item={item} feed={chat.feed} />
          ) : (
            <>
              <span className={s.main}>{own ?? toolName(body)}</span> {!own && <Subject input={input} />}
            </>
          )}{" "}
          <Status status={status} />
        </>
      }
      beside={
        // A popout has no way yet to have the main window open a run.
        run !== undefined &&
        mainWindow() && (
          <Button size="sm" onClick={() => openTarget({ kind: "run", id: run }, { place: "preview" })}>
            실행 보기
          </Button>
        )
      }
    >
      {() => (
        <>
          {input && (
            <>
              <TextHead label="입력" />
              <div className={s.code}>{indented(input)}</div>
            </>
          )}
          {name.startsWith("/") ? (
            <Said item={item} output={output} />
          ) : (
            <Output output={output} growing={item.open} keep={`${item.position}:output`} label="출력" />
          )}
        </>
      )}
    </Fold>
  );
}

import { type ReactNode, useContext } from "react";
import type { ChatField, ItemStatus, TimelineItem } from "../../../rpc/gen/rpc";
import { toDraft } from "./answer";
import s from "./Chat.module.css";
import { noticeText, openTail, rowName } from "./chatText";
import { Markdown } from "./markdown/Markdown";
import { QuestionForm } from "./QuestionForm";
import { AnsweringContext } from "./RequestCard";
import { CommandRow } from "./rows/CommandRow";
import { FilesRow } from "./rows/FilesRow";
import { Fold, Status } from "./rows/Fold";
import { Output } from "./rows/Output";
import { firstLine, startsOpen } from "./rows/summary";
import { ToolRow } from "./rows/ToolRow";
import { usePressPath } from "./taskFiles";

export const COMPACTION: Record<ItemStatus, string> = {
  running: "문맥을 압축하는 중…",
  done: "문맥을 압축했습니다",
  failed: "문맥을 압축하지 못했습니다",
  refused: "문맥을 압축하지 못했습니다",
  stopped: "문맥 압축을 중단했습니다",
};
/** Text of the tool as characters. While it still grows, only its end is drawn. */
function Text({ text, open }: { text: string; open: boolean }) {
  const end = open ? openTail(text) : { text, cut: false };
  return (
    <>
      {end.cut && <p className={s.note}>앞부분은 끝난 뒤에 보입니다</p>}
      <div className={s.text}>{end.text}</div>
    </>
  );
}

/** Questions the next instruction answers: a form under the last answer, else text. */
function Questions({ fields, position, asks }: { fields: ChatField[]; position: number; asks: boolean }) {
  const chat = useContext(AnsweringContext);
  if (asks && chat && fields.length > 0)
    return (
      <QuestionForm
        keep={`${position}:questions`}
        fields={fields}
        buttonKey={`a${position}`}
        onSend={(values) => chat.compose(toDraft(fields, values))}
      />
    );
  return fields.map((question, index) => (
    <p key={index} className={s.text}>
      {question.label || question.name}
      {question.options.length > 0 && `: ${question.options.map((option) => option.label).join(", ")}`}
    </p>
  ));
}

/** Nothing was thought that can be read: such a row takes no room. */
export const isBlank = ({ open, body }: TimelineItem) => body.kind === "thinking" && !open && !body.text.trim();

/** What a row says, by its kind. */
export function ItemView({
  item,
  workdir,
  asks,
  awaits,
  height,
}: {
  item: TimelineItem;
  workdir: string;
  /** This is the last answer: its questions can be answered. */
  asks: boolean;
  /** Its command or its change waits for the user's approval. */
  awaits: boolean;
  height?: number;
}): ReactNode {
  const { body, open } = item;
  const keep = `${item.position}:${body.kind}`;
  const onPath = usePressPath();
  switch (body.kind) {
    case "user":
      return (
        <>
          <strong className={s.who}>{rowName(body, "", item.byParent)}</strong>
          <Text text={body.text} open={open} />
        </>
      );
    case "answer":
      return (
        <>
          <Markdown text={body.text} open={open} keep={keep} height={height} onPath={onPath} />
          <Questions fields={body.questions} position={item.position} asks={asks} />
        </>
      );
    case "thinking":
      if (isBlank(item)) return null;
      return (
        <Fold
          keep={keep}
          head={
            <>
              <span className={s.main}>생각</span> <span className={s.about}>{firstLine(body.text)}</span>
            </>
          }
        >
          {() => <Markdown text={body.text} open={open} keep={keep} onPath={onPath} />}
        </Fold>
      );
    case "plan":
      return (
        <>
          <strong className={s.who}>계획</strong>
          <Markdown text={body.text} open={open} keep={keep} height={height} softBreaks onPath={onPath} />
        </>
      );
    case "command":
      return <CommandRow item={item} body={body} workdir={workdir} awaits={awaits} />;
    case "files":
      return <FilesRow item={item} body={body} awaits={awaits} />;
    case "tool":
      return <ToolRow item={item} body={body} />;
    case "request":
      // Its row draws a card, which reads more than the item.
      return null;
    case "compaction":
      return <p className={s.note}>{COMPACTION[body.status]}</p>;
    case "preparation":
      return (
        <Fold
          keep={keep}
          first={startsOpen(body)}
          head={
            <>
              <span className={s.main}>준비 명령</span> <Status status={body.status} exitCode={body.exitCode} />
            </>
          }
        >
          {() => <Output output={body.output} growing={open} keep={`${item.position}:output`} label="출력" />}
        </Fold>
      );
    case "notice":
      // Nobody asked for what follows, so it has a heading of its own.
      if (body.code === "startedByTool") return <h3 className={s.turn}>{noticeText(body)}</h3>;
      return (
        <p className={s.note} data-level={body.level}>
          {noticeText(body)}
        </p>
      );
    case "hidden":
      return <p className={s.note}>표시하지 않는 항목: {body.name}</p>;
  }
}

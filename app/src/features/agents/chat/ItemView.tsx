import { memo, type ReactNode, useContext, useLayoutEffect } from "react";
import type { ChatField, ChatFile, ChatOutput, ItemStatus, TimelineItem } from "../../../rpc/gen/rpc";
import { toDraft } from "./answer";
import s from "./Chat.module.css";
import { changeText, noticeText, openTail } from "./chatText";
import type { Feed } from "./feed";
import { Markdown } from "./markdown/Markdown";
import { QuestionForm } from "./QuestionForm";
import { AnsweringContext, RefuseOnly, RequestCard } from "./RequestCard";
import { RowBoundary } from "./RowBoundary";
import { useRow } from "./useFeed";

const STATUS: Record<ItemStatus, string> = {
  running: "실행 중",
  done: "완료",
  failed: "실패",
  refused: "거절됨",
  stopped: "중단됨",
};
const COMPACTION: Record<ItemStatus, string> = {
  running: "문맥을 압축하는 중…",
  done: "문맥을 압축했습니다",
  failed: "문맥을 압축하지 못했습니다",
  refused: "문맥을 압축하지 못했습니다",
  stopped: "문맥 압축을 중단했습니다",
};
/** Text of the tool as characters. While it still grows, only its end is drawn. */
function Text({ text, open, className = s.text }: { text: string; open: boolean; className?: string }) {
  const end = open ? openTail(text) : { text, cut: false };
  return (
    <>
      {end.cut && <p className={s.note}>앞부분은 끝난 뒤에 보입니다</p>}
      <div className={className}>{end.text}</div>
    </>
  );
}

function LeftOut({ bytes }: { bytes: number }) {
  return bytes > 0 ? <p className={s.note}>가운데 {Math.ceil(bytes / 1024)}KB를 줄였습니다</p> : null;
}

function Fold({ name, shown = false, children }: { name: string; shown?: boolean; children: ReactNode }) {
  return (
    <details open={shown}>
      <summary>{name}</summary>
      {children}
    </details>
  );
}

function Output({ output, open, shown }: { output: ChatOutput; open: boolean; shown?: boolean }) {
  if (!output.text && !output.leftOut) return null;
  return (
    <Fold name="출력" shown={shown}>
      <LeftOut bytes={output.leftOut} />
      <Text text={output.text} open={open} className={s.code} />
    </Fold>
  );
}

function Files({ files }: { files: ChatFile[] }) {
  return (
    <ul className={s.files}>
      {files.map((file, index) => (
        <li key={index}>
          <span>
            {changeText(file.change)} {file.path}
          </span>
          {(file.diff || file.leftOut > 0) && (
            <Fold name="변경 내용">
              <LeftOut bytes={file.leftOut} />
              <div className={s.code}>{file.diff}</div>
            </Fold>
          )}
        </li>
      ))}
    </ul>
  );
}

/** Questions the next instruction answers: a form under the last answer, else text. */
function Questions({ fields, position, asks }: { fields: ChatField[]; position: number; asks: boolean }) {
  const chat = useContext(AnsweringContext);
  if (asks && chat && fields.length > 0)
    return (
      <QuestionForm
        keep={`chat.form:${chat.task}:a${position}`}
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

function Body({ item, workdir, asks }: { item: TimelineItem; workdir: string; asks: boolean }): ReactNode {
  const { body, open } = item;
  const keep = `${item.position}:${body.kind}`;
  switch (body.kind) {
    case "user":
      return (
        <>
          <strong>나</strong>
          <Text text={body.text} open={open} />
        </>
      );
    case "answer":
      return (
        <>
          <Markdown text={body.text} open={open} keep={keep} />
          <Questions fields={body.questions} position={item.position} asks={asks} />
        </>
      );
    case "thinking":
      return (
        <Fold name="생각">
          <Markdown text={body.text} open={open} keep={keep} />
        </Fold>
      );
    case "plan":
      return (
        <Fold name="계획" shown>
          <Markdown text={body.text} open={open} keep={keep} softBreaks />
        </Fold>
      );
    case "command":
      return (
        <>
          <div className={s.code}>{`$ ${body.command}`}</div>
          {body.folder && body.folder !== workdir && <p className={s.note}>{body.folder}</p>}
          <p className={s.status}>
            <span>{STATUS[body.status]}</span>
            {!!body.exitCode && <span>종료 코드 {body.exitCode}</span>}
          </p>
          <Output output={body.output} open={open} />
        </>
      );
    case "files":
      return (
        <>
          <Files files={body.files} />
          {body.more > 0 && <p className={s.note}>외 {body.more}개</p>}
          <p className={s.status}>{STATUS[body.status]}</p>
        </>
      );
    case "tool":
      return (
        <>
          <strong>{body.server ? `${body.server} · ${body.name}` : body.name}</strong>
          <p className={s.status}>{STATUS[body.status]}</p>
          {body.input && (
            <Fold name="입력">
              <div className={s.code}>{body.input}</div>
            </Fold>
          )}
          <Output output={body.output} open={open} />
        </>
      );
    case "request":
      return <RequestCard item={item} body={body} />;
    case "compaction":
      return <p className={s.note}>{COMPACTION[body.status]}</p>;
    case "preparation":
      return (
        <>
          <strong>준비 명령</strong>
          <p className={s.status}>
            <span>{STATUS[body.status]}</span>
            {body.exitCode !== undefined && <span>종료 코드 {body.exitCode}</span>}
          </p>
          <Output output={body.output} open={open} shown />
        </>
      );
    case "notice":
      return (
        <p className={s.note} data-level={body.level}>
          {noticeText(body)}
        </p>
      );
    case "hidden":
      return <p className={s.note}>표시하지 않는 항목: {body.name}</p>;
  }
}

/** A request that wants an answer, or whose answer is on its way. */
function waits({ body }: TimelineItem) {
  return body.kind === "request" && (body.state.type === "open" || body.state.type === "answering");
}

/** One row of the list. Drawn again only when its own row changes. */
export const ItemView = memo(function ItemView({
  feed,
  position,
  workdir,
  asks,
  drawn,
}: {
  feed: Feed;
  position: number;
  workdir: string;
  /** This is the last answer: its questions can be answered. */
  asks: boolean;
  /** Tells the list that the row may have another height now. */
  drawn: () => void;
}) {
  const item = useRow(feed, position);
  // biome-ignore lint/correctness/useExhaustiveDependencies: Told again when what is drawn changes.
  useLayoutEffect(() => drawn(), [item, asks, drawn]);
  if (!item) return null;
  return (
    <div
      className={s.row}
      data-position={item.position}
      data-card={waits(item) || undefined}
      // Takes the focus of a button that goes away.
      tabIndex={item.body.kind === "request" ? -1 : undefined}
    >
      <RowBoundary
        body={item.body}
        below={
          item.body.kind === "request" && item.body.state.type === "open" && <RefuseOnly item={item} body={item.body} />
        }
      >
        <Body item={item} workdir={workdir} asks={asks} />
      </RowBoundary>
    </div>
  );
});

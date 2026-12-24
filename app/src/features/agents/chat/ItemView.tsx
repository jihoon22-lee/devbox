import { type ReactNode, useContext } from "react";
import type { ChatField, ChatFile, ChatOutput, ItemStatus, TimelineItem } from "../../../rpc/gen/rpc";
import { toDraft } from "./answer";
import s from "./Chat.module.css";
import { changeText, noticeText, openTail } from "./chatText";
import { Markdown } from "./markdown/Markdown";
import { useOpened } from "./opened";
import { QuestionForm } from "./QuestionForm";
import { AnsweringContext, RequestCard } from "./RequestCard";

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

interface FoldProps {
  /** "<position>:<part>": it stays as it is while its row is off screen, or another tab is looked at. */
  keep: string;
  name: string;
  /** Open until the reader folds it. */
  shown?: boolean;
  children: ReactNode;
}
function Fold({ keep, name, shown = false, children }: FoldProps) {
  const [open, setOpen] = useOpened(keep, shown);
  return (
    <details
      open={open}
      onToggle={({ currentTarget }) => {
        // The browser tells of one that is drawn open as well.
        if (currentTarget.open !== open) setOpen(currentTarget.open);
      }}
    >
      <summary>{name}</summary>
      {children}
    </details>
  );
}

function Output({ item, output, shown }: { item: TimelineItem; output: ChatOutput; shown?: boolean }) {
  if (!output.text && !output.leftOut) return null;
  return (
    <Fold keep={`${item.position}:output`} name="출력" shown={shown}>
      <LeftOut bytes={output.leftOut} />
      <Text text={output.text} open={item.open} className={s.code} />
    </Fold>
  );
}

function Files({ files, position }: { files: ChatFile[]; position: number }) {
  return (
    <ul className={s.files}>
      {files.map((file, index) => (
        <li key={index}>
          <span>
            {changeText(file.change)} {file.path}
          </span>
          {(file.diff || file.leftOut > 0) && (
            <Fold keep={`${position}:diff:${index}`} name="변경 내용">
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

/** What a row says, by its kind. */
export function ItemView({
  item,
  workdir,
  asks,
  height,
}: {
  item: TimelineItem;
  workdir: string;
  /** This is the last answer: its questions can be answered. */
  asks: boolean;
  height?: number;
}): ReactNode {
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
          <Markdown text={body.text} open={open} keep={keep} height={height} />
          <Questions fields={body.questions} position={item.position} asks={asks} />
        </>
      );
    case "thinking":
      return (
        <Fold keep={keep} name="생각">
          <Markdown text={body.text} open={open} keep={keep} />
        </Fold>
      );
    case "plan":
      return (
        <Fold keep={keep} name="계획" shown>
          <Markdown text={body.text} open={open} keep={keep} height={height} softBreaks />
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
          <Output item={item} output={body.output} />
        </>
      );
    case "files":
      return (
        <>
          <Files files={body.files} position={item.position} />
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
            <Fold keep={`${item.position}:input`} name="입력">
              <div className={s.code}>{body.input}</div>
            </Fold>
          )}
          <Output item={item} output={body.output} />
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
          <Output item={item} output={body.output} shown />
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

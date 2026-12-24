import { memo, type ReactNode } from "react";
import type {
  ChatAnswer,
  ChatFile,
  ChatItemBody,
  ChatOutput,
  ItemStatus,
  RequestState,
  TimelineItem,
} from "../../../rpc/gen/rpc";
import s from "./Chat.module.css";
import type { ListPlace } from "./ChatItems";
import { changeText, noticeText, openTail } from "./chatText";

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
const CHOICE: Record<Extract<ChatAnswer, { type: "choice" }>["choice"], string> = {
  allowOnce: "허용함",
  allowChat: "이 대화에서 계속 허용함",
  refuse: "거절함",
  refuseAndStop: "거절함",
  accept: "답함",
};

function requestLine(state: RequestState) {
  switch (state.type) {
    case "open":
      return "답을 기다립니다";
    case "answering":
      return "답을 보내는 중…";
    case "answered":
      return state.answer.type === "choice" ? CHOICE[state.answer.choice] : "답함";
    case "gone":
      return "답하지 않고 끝난 요청입니다";
  }
}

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

function Request({ body }: { body: Extract<ChatItemBody, { kind: "request" }> }) {
  const { ask } = body;
  return (
    <>
      {ask.type === "permission" ? (
        <>
          <div className={s.code}>{ask.subject}</div>
          {ask.folder && <p className={s.note}>{ask.folder}</p>}
          {ask.reason && <div className={s.text}>{ask.reason}</div>}
          {ask.files.length > 0 && <Files files={ask.files} />}
        </>
      ) : (
        <>
          <div className={s.text}>{ask.text}</div>
          <ul className={s.files}>
            {ask.fields.map((field, index) => (
              <li key={index}>{field.label || field.name}</li>
            ))}
          </ul>
        </>
      )}
      <p className={s.note}>{requestLine(body.state)}</p>
    </>
  );
}

function body(item: TimelineItem, workdir: string): ReactNode {
  const { body, open } = item;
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
          <Text text={body.text} open={open} />
          {body.questions.map((question, index) => (
            <p key={index} className={s.text}>
              {question.label || question.name}
              {question.options.length > 0 && `: ${question.options.map((option) => option.label).join(", ")}`}
            </p>
          ))}
        </>
      );
    case "thinking":
      return (
        <Fold name="생각">
          <Text text={body.text} open={open} />
        </Fold>
      );
    case "plan":
      return (
        <Fold name="계획" shown>
          <Text text={body.text} open={open} />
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
      return <Request body={body} />;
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

/** One row. Drawn again only when its row changes: a row that did not is the same object. */
export const ItemView = memo(function ItemView({
  item,
  workdir,
}: {
  item: TimelineItem;
  workdir: string;
  /** For a card that moves the list (the next task's approvals). */
  place: ListPlace;
}) {
  return <>{body(item, workdir)}</>;
});

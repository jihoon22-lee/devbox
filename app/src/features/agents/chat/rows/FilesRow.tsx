import type { ReactNode } from "react";
import type { ChatFile, ChatItemBody, ItemStatus, TimelineItem } from "../../../../rpc/gen/rpc";
import { Button } from "../../../../ui";
import { composing } from "../../../../workbench/input";
import s from "../Chat.module.css";
import { changeText } from "../chatText";
import { Copy } from "../markdown/CodeBlock";
import { useOpened } from "../opened";
import { copied, useTaskFiles } from "../taskFiles";
import { ChatDiff } from "./ChatDiff";
import { Fold, ShortPath, Status } from "./Fold";
import { changed } from "./summary";

/** The lines that came and went, when all of them are known. */
function Counts({ files }: { files: ChatFile[] }) {
  const unknown = files.some(({ diff, change }) => !diff && (change.type === "edit" || change.type === "delete"));
  const lines = unknown || !files.some(({ diff }) => diff) ? undefined : changed(files);
  return (
    lines && (
      <span className={s.state}>
        +{lines.added} −{lines.removed}
      </span>
    )
  );
}

/** `changeText`, with a short path. */
function Change({ change }: Pick<ChatFile, "change">) {
  if (change.type !== "move") return <span className={s.main}>{changeText(change)}</span>;
  return (
    <>
      <span className={s.main}>이동 →</span> <ShortPath path={change.to} />
    </>
  );
}

/** The path as the tool wrote it, and the ways from it. */
function Ways({ file: { path, change } }: { file: ChatFile }) {
  const files = useTaskFiles();
  const now = change.type === "move" ? change.to : path;
  const within = files.inside(now);
  return (
    <div className={s.ways}>
      {within === undefined || change.type === "delete" ? (
        <span>{now}</span>
      ) : (
        <button type="button" className={s.way} data-selectable onClick={() => files.open(within)}>
          {now}
        </button>
      )}
      {within === undefined && <Copy text={copied(now)} label="경로 복사" />}
      {within !== undefined && files.review && (
        <Button size="sm" onClick={() => files.review?.(within)}>
          변경 보기
        </Button>
      )}
    </div>
  );
}

interface FileProps {
  file: ChatFile;
  status: ItemStatus;
  awaits: boolean;
  keep: string;
  beside?: ReactNode;
}
function FileFold({ file, status, awaits, keep, beside }: FileProps) {
  return (
    <Fold
      keep={keep}
      beside={beside}
      head={
        <>
          <Change change={file.change} /> <ShortPath path={file.path} /> <Counts files={[file]} />{" "}
          <Status status={status} awaits={awaits} />
        </>
      }
    >
      {() => (
        <>
          <Ways file={file} />
          {/* Some tools tell the change only when it is made. */}
          {(file.diff || file.leftOut > 0 || status !== "running") && <ChatDiff file={file} keep={`${keep}:diff`} />}
        </>
      )}
    </Fold>
  );
}

export function FilesRow({
  item,
  body: { files, more, status },
  awaits,
}: {
  item: TimelineItem;
  body: Extract<ChatItemBody, { kind: "files" }>;
  awaits: boolean;
}): ReactNode {
  const keep = `${item.position}:files`;
  // The tool may name another file while it works: what is being read stays open under the line of all.
  const [reading] = useOpened(`${keep}:0`, false);
  const [first] = files;
  const { turn } = useTaskFiles();
  const id = item.turn;
  const beside = id !== null && turn && (
    <Button
      size="sm"
      onMouseDown={(event) => {
        if (composing()) event.preventDefault();
      }}
      onClick={() => {
        if (!composing()) turn(id);
      }}
    >
      이 회차의 변경
    </Button>
  );
  if (first && files.length + more === 1)
    return <FileFold beside={beside} file={first} status={status} awaits={awaits} keep={`${keep}:0`} />;
  return (
    <Fold
      keep={keep}
      first={reading}
      beside={beside}
      head={
        <>
          <span className={s.main}>파일 {files.length + more}개</span> {first && <ShortPath path={first.path} />}{" "}
          {/* The lines of the files that were left out are not known. */}
          {more === 0 && <Counts files={files} />} <Status status={status} awaits={awaits} />
        </>
      }
    >
      {() => (
        <>
          {files.map((file, index) => (
            <FileFold key={index} file={file} status={status} awaits={awaits} keep={`${keep}:${index}`} />
          ))}
          {more > 0 && <p className={s.note}>외 {more}개</p>}
        </>
      )}
    </Fold>
  );
}

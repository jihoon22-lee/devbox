import { useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button, Dialog } from "../../../ui";
import { CodeView } from "../../../ui/code/CodeView";
import { composing } from "../../../workbench/input";
import folder from "../../folders/Folders.module.css";
import { useParts } from "../chat/parts/parts";
import { useTaskFiles } from "../chat/taskFiles";
import { shown } from "../chat/unseen";
import type { AgentTask } from "../model";
import { QuoteBody, QuoteButton } from "./QuoteDialog";
import { type QuoteSource, relativePath, sourceText } from "./quote";
import type { Reviewed } from "./reviewQuotes";

type Readable = Extract<QuoteSource, { kind: "note" | "file" | "diff" }>;

export function ChangedQuotes({
  task,
  quotes,
  onCancel,
  onSend,
}: {
  task: AgentTask;
  quotes: Reviewed[];
  onCancel(): void;
  onSend(): void;
}) {
  const files = useTaskFiles();
  const [again, show] = useState<{ source: Readable; id: string }>();
  const changed = quotes.filter((q) => q.changed || q.redacted);
  const first = changed.find((q) => q.changed && !q.reference);
  const cancel = () => {
    if (!composing()) onCancel();
  };
  if (again) return <Current task={task} source={again.source} replaceId={again.id} close={cancel} />;
  const choose = () => {
    if (composing()) return;
    if (!first) return;
    let source: Readable | undefined;
    useParts.getState().change(task.id, (now) => ({
      ...now,
      quotes: now.quotes.map((q) => {
        if (q.id !== first.id) return q;
        if (q.source.kind === "file" || q.source.kind === "diff" || q.source.kind === "note") source = q.source;
        return { ...q, changed: first.changed };
      }),
    }));
    if (!source) return cancel();
    if (source.kind !== "note" && source.task === task.id) {
      const path = relativePath(source);
      if (path && files.inside(path) === path && source.from) {
        cancel();
        if (files.quote) files.quote(path, source.from, first.id);
        else files.open(path, source.from);
        return;
      }
    }
    show({ source, id: first.id });
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) cancel();
      }}
      title="인용한 뒤 바뀐 내용이 있습니다"
      width={620}
      footer={
        <>
          <Button onClick={cancel}>취소</Button>
          {first && <Button onClick={choose}>지금 내용으로 다시 고르기</Button>}
          <Button
            onClick={() => {
              if (!composing()) onSend();
            }}
          >
            그때 내용으로 보내기
          </Button>
        </>
      }
    >
      <ul>
        {changed.map((q) => (
          <li key={q.id} data-changed={q.changed}>
            {sourceText(q.source)}
            {(q.redacted || q.reference) && <QuoteBody quote={q} />}
            {q.reference && q.changed === "changed" && <span>원본이 바뀌었습니다. 저장된 인용을 보냅니다.</span>}
            {q.changed === "gone" && <span>지금 내용을 읽지 못했습니다</span>}
            {q.changed === "unknown" && <span>지금 내용과 견줄 수 없습니다</span>}
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

/** A note or shell folder cannot be opened relative to the receiving task. Use the original view only. */
function Current({
  task,
  source,
  replaceId,
  close,
}: {
  task: AgentTask;
  source: Readable;
  replaceId: string;
  close(): void;
}) {
  const path = source.kind === "note" ? source.path : relativePath(source);
  const view = source.kind !== "note" ? source.view : undefined;
  const file = useRpcQuery(
    "folders.read",
    { view: view ?? "", path: path ?? "" },
    { enabled: !!view && !!path, staleTime: 0 },
  );
  const note = useRpcQuery("notes.read", { path: source.path }, { enabled: source.kind === "note", staleTime: 0 });
  const read = source.kind === "note" ? note : file;
  const [range, select] = useState<{
    from: number;
    to: number;
    text: string;
    startColumn?: number;
    endColumn?: number;
  }>();
  const name = shown(source.path);
  const error =
    read.error || (!view && source.kind !== "note") || (read.isFetchedAfterMount && read.data?.text == null);
  return (
    <Dialog
      open
      title="지금 내용으로 다시 고르기"
      width={760}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={<Button onClick={close}>취소</Button>}
    >
      <strong>{name}</strong>
      {error ? (
        <p role="alert">
          지금 내용을 읽지 못했습니다 {read.error && <Button onClick={() => void read.refetch()}>다시 시도</Button>}
        </p>
      ) : read.isFetchedAfterMount && read.data?.text != null ? (
        <>
          <div className={folder.code} style={{ height: "45vh", overflow: "auto" }}>
            <CodeView
              readOnly
              value={read.data.text}
              ariaLabel={name}
              exactSelection={source.kind === "note"}
              onSelectLines={select}
              reveal={{ line: source.from ?? 1, version: 1 }}
            />
          </div>
          {range && (
            <QuoteButton
              key={`${range.from}-${range.to}-${range.startColumn}-${range.endColumn}`}
              task={task}
              replaceId={replaceId}
              raw={range.text}
              onAdded={close}
              source={
                source.kind === "note"
                  ? {
                      kind: "note",
                      root: source.root,
                      path: source.path,
                      from: range.from,
                      to: range.to,
                      startColumn: range.startColumn,
                      endColumn: range.endColumn,
                    }
                  : { kind: "file", view, path: path ?? source.path, from: range.from, to: range.to }
              }
            />
          )}
        </>
      ) : (
        <p role="status">파일 불러오는 중…</p>
      )}
    </Dialog>
  );
}

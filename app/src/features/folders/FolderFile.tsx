import { useEffect, useState } from "react";
import type { RpcError } from "../../rpc/client";
import type { ReadOnlyReason } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { Button } from "../../ui";
import { CodeView } from "../../ui/code/deferredCode";
import { composing } from "../../workbench/input";
import { useKeptScroll } from "../../workbench/kept";
import { usePane } from "../../workbench/pane";
import type { AgentTask } from "../agents/model";
import { QuoteButton } from "../agents/quotes/QuoteDialog";
import { FolderProblem } from "./FolderProblem";
import s from "./Folders.module.css";

const UNREADABLE: Partial<Record<ReadOnlyReason, string>> = {
  too_large: "파일이 너무 커서 볼 수 없습니다.",
  binary: "텍스트가 아닌 파일이라 볼 수 없습니다.",
  encoding: "UTF-8이 아닌 파일이라 볼 수 없습니다.",
};

export function FolderFile({
  task,
  onQuote,
  view,
  path,
  lost,
  reveal,
}: {
  task?: AgentTask;
  onQuote?(): void;
  view: string;
  path: string;
  lost: (cause: RpcError) => void;
  reveal?: { line: number; version: number; replaceId?: string };
}) {
  const { active } = usePane();
  const [ended, end] = useState<number>();
  const replaceId = reveal?.version === ended ? undefined : reveal?.replaceId;
  useEffect(() => {
    if (!replaceId || !active) return;
    const cancel = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing && !composing()) end(reveal?.version);
    };
    document.addEventListener("keydown", cancel);
    return () => document.removeEventListener("keydown", cancel);
  }, [replaceId, active, reveal?.version]);
  const file = useRpcQuery("folders.read", { view, path }, { staleTime: 0 });
  const [range, select] = useState<{ from: number; to: number; text: string }>();
  const reason = file.data?.unreadable;
  const scrollRef = useKeptScroll(`file:${path}`);
  return (
    <>
      {replaceId && (
        <div>
          지금 내용으로 다시 고르기{" "}
          <Button size="sm" onClick={() => end(reveal?.version)}>
            취소
          </Button>
        </div>
      )}
      {file.isPending && (
        <p role="status" className={s.note}>
          파일 불러오는 중…
        </p>
      )}
      {file.error && <FolderProblem error={file.error} lost={lost} />}
      {reason && <p className={s.note}>{UNREADABLE[reason] ?? "볼 수 없는 파일입니다."}</p>}
      {file.data && !reason && (
        <>
          {range && (
            <div>
              <QuoteButton
                key={JSON.stringify([view, path, range.from, range.to, replaceId])}
                replaceId={replaceId}
                onAdded={replaceId ? () => end(reveal?.version) : undefined}
                task={task}
                raw={range.text}
                onQuote={onQuote}
                source={{
                  kind: "file",
                  path,
                  from: range.from,
                  to: range.to,
                  ...(task ? { task: task.id } : { view }),
                }}
              />
            </div>
          )}
          <div className={s.code}>
            <CodeView
              value={file.data.text ?? ""}
              language={path.slice(path.lastIndexOf("/") + 1)}
              ariaLabel={path}
              onSelectLines={select}
              readOnly
              scrollRef={scrollRef}
              // Not in the text of an earlier look: the one that replaces it would lose the line again.
              reveal={file.isFetchedAfterMount ? reveal : undefined}
            />
          </div>
        </>
      )}
    </>
  );
}

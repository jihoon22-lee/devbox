import type { RpcError } from "../../rpc/client";
import type { ReadOnlyReason } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { CodeView } from "../../ui/code/CodeView";
import { useKeptScroll } from "../../workbench/kept";
import { FolderProblem } from "./FolderProblem";
import s from "./Folders.module.css";

const UNREADABLE: Partial<Record<ReadOnlyReason, string>> = {
  too_large: "파일이 너무 커서 볼 수 없습니다.",
  binary: "텍스트가 아닌 파일이라 볼 수 없습니다.",
  encoding: "UTF-8이 아닌 파일이라 볼 수 없습니다.",
};

export function FolderFile({
  view,
  path,
  lost,
  reveal,
}: {
  view: string;
  path: string;
  lost: (cause: RpcError) => void;
  reveal?: { line: number; version: number };
}) {
  const file = useRpcQuery("folders.read", { view, path }, { staleTime: 0 });
  const reason = file.data?.unreadable;
  const scrollRef = useKeptScroll(`file:${path}`);
  return (
    <>
      {file.isPending && (
        <p role="status" className={s.note}>
          파일 불러오는 중…
        </p>
      )}
      {file.error && <FolderProblem error={file.error} lost={lost} />}
      {reason && <p className={s.note}>{UNREADABLE[reason] ?? "볼 수 없는 파일입니다."}</p>}
      {file.data && !reason && (
        <div className={s.code}>
          <CodeView
            value={file.data.text ?? ""}
            language={path.slice(path.lastIndexOf("/") + 1)}
            ariaLabel={path}
            readOnly
            scrollRef={scrollRef}
            // Not in the text of an earlier look: the one that replaces it would lose the line again.
            reveal={file.isFetchedAfterMount ? reveal : undefined}
          />
        </div>
      )}
    </>
  );
}

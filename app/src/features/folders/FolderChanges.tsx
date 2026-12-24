import type { RpcError } from "../../rpc/client";
import type { FolderChange, FolderChangeStatus } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { SourceDiff } from "../source/SourceDiff";
import { FolderFile } from "./FolderFile";
import { FolderProblem } from "./FolderProblem";
import s from "./Folders.module.css";

const STATUS: Record<FolderChangeStatus, string> = {
  added: "추가",
  modified: "수정",
  deleted: "삭제",
  conflicted: "충돌",
  untracked: "새 파일",
};
/** Shown as their content: there is nothing, or no single side, to compare with. */
const WHOLE: readonly FolderChangeStatus[] = ["added", "untracked", "conflicted"];
const PARTIAL = "항목이 많아 일부만 보입니다.";

interface Props {
  view: string;
  selected?: string;
  onSelect: (path: string) => void;
  lost: (cause: RpcError) => void;
}

export function FolderChanges({ view, selected, onSelect, lost }: Props) {
  const changes = useRpcQuery("folders.changes", { view }, { staleTime: 0 });
  const items = changes.data?.items ?? [];
  const current = items.find((item) => item.path === selected);
  return (
    <>
      {items.some((item) => item.filtered) && (
        <p className={s.note}>Git 필터를 쓰는 파일은 바뀌지 않았어도 바뀐 것으로 보일 수 있습니다.</p>
      )}
      {changes.data?.truncated && <p className={s.note}>{PARTIAL}</p>}
      <div className={s.split}>
        <div className={s.side}>
          {changes.isPending && (
            <p role="status" className={s.note}>
              변경 불러오는 중…
            </p>
          )}
          {changes.error && <FolderProblem error={changes.error} lost={lost} />}
          {changes.data && !items.length && <p className={s.note}>변경이 없습니다.</p>}
          <ul className={s.tree} aria-label="바뀐 파일">
            {items.map((item) => (
              <li key={item.path}>
                <button
                  type="button"
                  className={`${s.entry} ${s.change}`}
                  aria-current={selected === item.path || undefined}
                  onClick={() => onSelect(item.path)}
                >
                  <span>{item.path}</span>
                  <small>{STATUS[item.status]}</small>
                </button>
              </li>
            ))}
          </ul>
        </div>
        <div className={s.content}>{current && <Changed view={view} change={current} lost={lost} />}</div>
      </div>
    </>
  );
}

function Changed({ view, change, lost }: { view: string; change: FolderChange; lost: (cause: RpcError) => void }) {
  if (change.repository) return <p className={s.note}>안에 있는 다른 Git 저장소입니다.</p>;
  if (WHOLE.includes(change.status)) {
    // Reading either would only answer that there is no such file.
    if (change.link) return <p className={s.note}>링크입니다.</p>;
    if (change.submodule) return <p className={s.note}>하위 모듈입니다.</p>;
    return <FolderFile key={change.path} view={view} path={change.path} lost={lost} />;
  }
  return <Patch key={change.path} view={view} path={change.path} lost={lost} />;
}

function Patch({ view, path, lost }: { view: string; path: string; lost: (cause: RpcError) => void }) {
  const patch = useRpcQuery("folders.patch", { view, path }, { staleTime: 0 });
  return (
    <>
      {patch.isPending && (
        <p role="status" className={s.note}>
          변경 불러오는 중…
        </p>
      )}
      {patch.error && <FolderProblem error={patch.error} lost={lost} />}
      {patch.data?.truncated && <p className={s.note}>{PARTIAL}</p>}
      {patch.data?.missing ? (
        <p className={s.note}>이 파일의 이전 내용은 아직 받아 오지 않아 볼 수 없습니다.</p>
      ) : (
        patch.data && <SourceDiff mode="review" path={path} snapshot={patch.data} />
      )}
    </>
  );
}

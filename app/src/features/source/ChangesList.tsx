import type { FileChange, SourceFile, SourceTarget } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { usePageVisible } from "../../shell/visibility";
import { Banner, Button } from "../../ui";
import { gitError } from "./gitState";
export type SourceSelection = { path: string; staged: boolean; conflicted: boolean };
type SourceChangesProps = {
  mode?: "source";
  target: SourceTarget;
  selected?: SourceSelection;
  /** `twice`: a double press, which keeps what it opens. */
  onSelect: (selection: SourceSelection, twice: boolean) => void;
};
type ReviewChangesProps = {
  mode: "review";
  files: readonly FileChange[];
  selectedPath?: string;
  onSelectPath: (path: string) => void;
  isSeen?: (file: FileChange) => boolean;
  className?: string;
  itemClassName?: string;
};
export function ChangesList(props: SourceChangesProps | ReviewChangesProps) {
  return props.mode === "review" ? <ReviewChanges {...props} /> : <SourceChanges {...props} />;
}
function ReviewChanges({ files, selectedPath, onSelectPath, isSeen, className, itemClassName }: ReviewChangesProps) {
  const labels = { added: "A", modified: "M", deleted: "D", renamed: "R", unmerged: "U" };
  const descriptions = {
    added: "추가됨",
    modified: "수정됨",
    deleted: "삭제됨",
    renamed: "이름 바꿈",
    unmerged: "충돌",
  };
  return (
    <nav className={className} aria-label="변경한 파일">
      {files.map((file) => (
        <button
          key={file.path}
          type="button"
          className={itemClassName}
          aria-current={file.path === selectedPath ? "true" : undefined}
          onClick={() => onSelectPath(file.path)}
        >
          <abbr title={descriptions[file.status]}>{labels[file.status]}</abbr>{" "}
          {file.oldPath ? `${file.oldPath} → ${file.path}` : file.path} · +{file.added} −{file.removed}{" "}
          {isSeen?.(file) && "✓ 봤음"}
        </button>
      ))}
    </nav>
  );
}
function SourceChanges({ target, selected, onSelect }: SourceChangesProps) {
  const visible = usePageVisible();
  const status = useRpcQuery(
    "git.status",
    { target },
    {
      staleTime: 0,
      refetchInterval: visible ? 15000 : false,
    },
  );
  const files = status.data?.files ?? [];
  const groups: { name: string; staged: boolean; files: SourceFile[] }[] = [
    { name: "충돌", staged: false, files: files.filter((file) => file.conflicted) },
    {
      name: "스테이징됨",
      staged: true,
      files: files.filter(
        (file) => !file.conflicted && file.indexStatus !== "." && file.indexStatus !== " " && file.indexStatus !== "?",
      ),
    },
    {
      name: "스테이징하지 않음",
      staged: false,
      files: files.filter((file) => !file.conflicted && file.worktreeStatus !== "." && file.worktreeStatus !== " "),
    },
  ];
  const select = (file: SourceFile, staged: boolean, twice: boolean) =>
    onSelect({ path: file.path, staged, conflicted: file.conflicted }, twice);
  return (
    <section aria-label="변경 목록">
      <Button onClick={() => void status.refetch()}>변경 목록 새로고침</Button>
      {status.error && <Banner tone="danger">{gitError(status.error)}</Banner>}
      {status.isPending && <p role="status">변경 목록 불러오는 중…</p>}
      {groups.map((group) => (
        <section key={group.name} aria-label={group.name}>
          <h3>
            {group.name} ({group.files.length})
          </h3>
          <ul>
            {group.files.map((file) => (
              <li key={file.path}>
                <Button
                  // Not while reading again: Chromium takes the focus from a disabled button for good.
                  disabled={!!status.error}
                  aria-pressed={selected?.path === file.path && selected.staged === group.staged}
                  onClick={() => select(file, group.staged, false)}
                  onDoubleClick={() => select(file, group.staged, true)}
                >
                  {file.path}
                  {file.oldPath ? ` ← ${file.oldPath}` : ""}
                </Button>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {status.data?.warnings.map((warning) => (
        <Banner key={warning.key} tone="warn">
          저장소 설정 {warning.key}은 이 작업에서 사용하지 않습니다.
        </Banner>
      ))}
    </section>
  );
}

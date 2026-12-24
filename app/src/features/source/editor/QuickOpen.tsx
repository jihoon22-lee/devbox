import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { SearchQuery } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { Dialog } from "../../../ui";
import { keyId } from "../../documents/offlineJournal";
import { useSearchStream } from "../../search/useSearchStream";
import { openGitTools } from "../gitTools";
import s from "../source.module.css";
import { useSource } from "../store";
import { rankFiles, trimFileQuery } from "./quickOpenRanking";

// Scroll only the list, keeping the dialog and input focus in place.
function revealRow(list: HTMLUListElement | null, index: number) {
  const row = list?.children[index];
  if (!list || !(row instanceof HTMLElement)) return;
  const top = row.offsetTop;
  const bottom = top + row.offsetHeight;
  if (top < list.scrollTop) list.scrollTop = top;
  else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = Math.min(top, bottom - list.clientHeight);
}

export function QuickOpen({ projectId, onClose }: { projectId: string; onClose(): void }) {
  const [text, setText] = useState("");
  const [query, setQuery] = useState<SearchQuery>();
  const [selection, setSelection] = useState<string>();
  const list = useRef<HTMLUListElement>(null);
  const recent = useSource((s) => s.recent);
  const searching = useMemo(() => !!trimFileQuery(text), [text]);
  useEffect(() => {
    if (!searching) return;
    const timer = setTimeout(
      () =>
        setQuery({ text, scopes: ["files"], projectIds: [projectId], regex: false, caseSensitive: false, limit: 300 }),
      120,
    );
    return () => clearTimeout(timer);
  }, [text, projectId, searching]);
  // Disconnect the old stream on input, before the next debounce fires.
  const current = query?.text === text && query.projectIds?.[0] === projectId;
  const result = useSearchStream(current ? query : undefined);
  const pending = searching && !current;
  const refreshing = pending || (current && result.refreshing);
  const error = current && result.error;
  const emptySearch = result.truncated.includes("files")
    ? "검색 결과가 너무 많습니다. 검색어를 더 구체적으로 입력하세요."
    : "일치하는 파일이 없습니다.";
  const files = useMemo(
    () => (pending ? [] : rankFiles(text, result.groups.files, recent, `project:${projectId}`)),
    [pending, text, result.groups.files, recent, projectId],
  );
  // Partial results can reorder. Pin only a completed default or an explicit arrow choice.
  const selected = selection === undefined ? 0 : files.findIndex((file) => keyId(file) === selection);
  useEffect(() => {
    if (!refreshing && !error && selection === undefined && files[0]) setSelection(keyId(files[0]));
  }, [files, selection, refreshing, error]);
  useLayoutEffect(() => {
    // A new result can change the height of earlier rows even at the same selected index.
    if (files[selected]) revealRow(list.current, selected);
  }, [files, selected]);
  const choose = (index: number) => {
    const file = files[index];
    if (!file || refreshing || error) return;
    onClose();
    // The code tabs are in the Git tools pane: without it the file would not be seen.
    if (openGitTools(projectId)) void useSource.getState().open(file, { reveal: true });
  };
  return (
    <Dialog open title="빠른 열기" onOpenChange={(open) => !open && onClose()}>
      <input
        className={s.quickInput}
        aria-label="파일 이름"
        aria-controls="source-quick-files"
        aria-activedescendant={files[selected] ? `source-quick-${selected}` : undefined}
        value={text}
        onChange={(e) => {
          setText(e.currentTarget.value);
          setQuery(undefined);
          setSelection(undefined);
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            const next = selected + (e.key === "ArrowDown" ? 1 : -1);
            const index = Math.max(0, Math.min(next, files.length - 1));
            const file = files[index];
            if (file) {
              setSelection(keyId(file));
              if (index === selected) revealRow(list.current, index);
            }
          }
          if (e.key === "Enter") {
            e.preventDefault();
            choose(selected);
          }
        }}
      />
      {refreshing && <p role="status">파일 찾는 중…</p>}
      {error && <p role="alert">{messageText(error.code, error.detail, error.diagnosticId)}</p>}
      <ul ref={list} id="source-quick-files" className={s.results} role="listbox" aria-label="파일 검색 결과">
        {files.map((file, index) => (
          <li key={keyId(file)}>
            <button
              id={`source-quick-${index}`}
              type="button"
              role="option"
              aria-selected={index === selected}
              disabled={refreshing || !!error}
              onClick={() => choose(index)}
            >
              {file.path}
            </button>
          </li>
        ))}
      </ul>
      {!files.length && !refreshing && !error && (
        <p>{searching ? emptySearch : "최근에 연 파일이 없습니다. 파일 이름을 입력하세요."}</p>
      )}
    </Dialog>
  );
}

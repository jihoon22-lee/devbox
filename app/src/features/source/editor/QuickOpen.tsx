import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { SearchQuery } from "../../../rpc/gen/rpc";
import { Dialog } from "../../../ui";
import { keyId } from "../../documents/offlineJournal";
import { SearchFeedback } from "../../search/SearchFeedback";
import { type SearchGroups, useSearchStream } from "../../search/useSearchStream";
import { openFile } from "../openFile";
import s from "../source.module.css";
import { useSource } from "../store";
import { fullFilePreview, rankFiles, trimFileQuery } from "./quickOpenRanking";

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
  const [composing, setComposing] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const ime = useRef(false);
  const [query, setQuery] = useState<SearchQuery>();
  const [selection, setSelection] = useState<string>();
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const root = `project:${projectId}`;
  const recent = useSource((s) => s.recent);
  const searching = useMemo(() => !!trimFileQuery(text), [text]);
  useLayoutEffect(() => () => clearTimeout(timer.current), []);
  // Start the debounce at the edit, before React removes the previous rows.
  // Composition and change can arrive together before the next render.
  const edit = (text: string, inComposition = ime.current) => {
    ime.current = inComposition;
    clearTimeout(timer.current);
    setComposing(inComposition);
    setText(text);
    setQuery(undefined);
    setSelection(undefined);
    if (inComposition || !trimFileQuery(text)) return;
    timer.current = setTimeout(
      () =>
        setQuery({ text, scopes: ["files"], projectIds: [projectId], regex: false, caseSensitive: false, limit: 300 }),
      20,
    );
  };
  const current = !composing && query?.text === text && query.projectIds?.[0] === projectId;
  const previewFull = useCallback(({ files }: SearchGroups) => fullFilePreview(files, root), [root]);
  const result = useSearchStream(current ? query : undefined, undefined, previewFull);
  const pending = composing || (searching && !current);
  const refreshing = pending || (current && (result.refreshing || result.waiting));
  const error = current && result.error;
  const { files, truncated } = useMemo(
    () => (pending ? { files: [], truncated: false } : rankFiles(text, result.groups.files, recent, root)),
    [pending, text, result.groups.files, recent, root],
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
    openFile(file, { place: "preview" });
  };
  const isImeKey = (event: KeyboardEvent) => ime.current || event.isComposing || event.keyCode === 229;
  return (
    <Dialog
      open
      title="빠른 열기"
      onOpenChange={(open) => !open && onClose()}
      onEscapeKeyDown={(event) => {
        // Radix handles Escape on document capture, before the input's keydown.
        if (isImeKey(event)) event.preventDefault();
      }}
    >
      <input
        ref={input}
        className={s.quickInput}
        aria-label="파일 이름"
        aria-controls="source-quick-files"
        aria-activedescendant={files[selected] ? `source-quick-${selected}` : undefined}
        value={text}
        onChange={(e) => edit(e.currentTarget.value)}
        onCompositionStart={(e) => edit(e.currentTarget.value, true)}
        onCompositionEnd={(e) => edit(e.currentTarget.value, false)}
        onKeyDown={(e) => {
          if (isImeKey(e.nativeEvent)) return;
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
      {refreshing && !composing && !result.waiting && <p role="status">파일 찾는 중…</p>}
      {current && (
        <SearchFeedback
          result={result}
          input={input}
          limited={truncated ? "files" : undefined}
          empty={!files.length ? "일치하는 파일이 없습니다." : undefined}
        />
      )}
      <ul ref={list} id="source-quick-files" className={s.results} role="listbox" aria-label="파일 검색 결과">
        {files.map((file, index) => (
          <li key={keyId(file)} role="none">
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
      {!files.length && !searching && !composing && <p>최근에 연 파일이 없습니다. 파일 이름을 입력하세요.</p>}
    </Dialog>
  );
}

import { useQueryClient } from "@tanstack/react-query";
import { NoteRow, useRowMenus } from "./NoteRow";
import { NotesErrorState } from "./NotesErrorState";
import { folderOf } from "./notePaths";
import s from "./notes.module.css";
import { useNoteList } from "./useNoteList";
import { useNoteSearch } from "./useNoteSearch";
import { useNoteTree } from "./useNoteTree";

/** The find box above the tabs. Down goes to the first result. */
export function NoteSearch({ onDown }: { onDown(): void }) {
  const query = useNoteList((state) => state.query);
  return (
    <div className={s.find}>
      <input
        type="search"
        aria-label="노트 찾기"
        placeholder="노트 찾기"
        value={query}
        onChange={(event) => useNoteList.setState({ query: event.target.value })}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Escape" && query) {
            event.preventDefault();
            useNoteList.setState({ query: "" });
          }
          if (event.key === "ArrowDown") {
            event.preventDefault();
            onDown();
          }
        }}
      />
    </div>
  );
}

/** An empty result: the note asked for may still be one that was not read. */
export function NothingFound({ children }: { children: string }) {
  const incomplete = useNoteTree().data?.incomplete;
  return (
    <>
      <p className={s.notice}>{children}</p>
      {incomplete && <p className={s.notice}>노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.</p>}
    </>
  );
}

/** What stands in place of the tab's body while the find box has text. */
export function NoteResults() {
  const text = useNoteList((state) => state.query);
  const { items, truncated, error } = useNoteSearch(text);
  const { menuOf, dialog } = useRowMenus();
  const cache = useQueryClient();
  const again = () => void cache.refetchQueries({ queryKey: ["search.notes"], type: "active" });
  return (
    <div className={s.scroll}>
      {error && <NotesErrorState error={error} retry={again} />}
      {items && !items.length && <NothingFound>{`‘${text}’이 들어 있는 노트가 없습니다.`}</NothingFound>}
      <ul className={s.results}>
        {items?.map((hit) => (
          <li key={hit.path}>
            <NoteRow
              path={hit.path}
              title={hit.title}
              folder={folderOf(hit.path)}
              hit={hit}
              snippet={hit.snippet}
              menuLabel={`${hit.title} 메뉴`}
              menu={menuOf(hit.path)}
            />
          </li>
        ))}
      </ul>
      {truncated && <p className={s.notice}>앞의 50개만 보입니다. 낱말을 더 넣어 주세요.</p>}
      {dialog}
    </div>
  );
}

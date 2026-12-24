import { useQueryClient } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { NoteRow } from "./NoteRow";
import { NothingFound } from "./NoteSearch";
import { NotesErrorState } from "./NotesErrorState";
import { useVaultNotes } from "./noteMemory";
import { folderOf, stem } from "./notePaths";
import s from "./notes.module.css";
import { useNoteSearch } from "./useNoteSearch";
import { useNoteTree } from "./useNoteTree";

/** One note of the vault: the recent ones, or what was found. None is chosen until the user presses one. */
export function NotePicker({ value, onChoose }: { value: string; onChoose(path: string): void }) {
  const [text, setText] = useState("");
  const { items, error } = useNoteSearch(text);
  const { recent } = useVaultNotes();
  const cache = useQueryClient();
  const tree = useNoteTree().data?.items;
  const titles = useMemo(() => new Map(tree?.map(({ path, title }) => [path, title.trim()])), [tree]);
  const finding = !!text.trim();
  const rows = finding ? items : recent.map((path) => ({ path, title: titles.get(path) || stem(path) }));
  return (
    <>
      <label className={s.field}>
        노트 찾기
        <input type="search" value={text} onChange={(event) => setText(event.target.value)} />
      </label>
      {error && (
        <NotesErrorState
          error={error}
          retry={() => void cache.refetchQueries({ queryKey: ["search.notes"], type: "active" })}
        />
      )}
      {finding && items && !items.length && <NothingFound>{`‘${text}’이 들어 있는 노트가 없습니다.`}</NothingFound>}
      <ul className={`${s.results} ${s.picker}`} aria-label={finding ? "찾은 노트" : "최근 노트"}>
        {rows?.map(({ path, title }) => (
          <li key={path}>
            <NoteRow
              path={path}
              title={title}
              folder={folderOf(path)}
              chosen={path === value}
              onChoose={() => onChoose(path)}
            />
          </li>
        ))}
      </ul>
    </>
  );
}

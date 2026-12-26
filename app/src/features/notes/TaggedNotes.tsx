import { useInfiniteQuery } from "@tanstack/react-query";
import type { RpcError } from "../../rpc/client";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { NoteRow, useRowMenus } from "./NoteRow";
import { NothingFound } from "./NoteSearch";
import { NotesErrorState } from "./NotesErrorState";
import { folderOf } from "./notePaths";
import s from "./notes.module.css";
import { useNoteList } from "./useNoteList";

/** The notes carrying one tag, 256 at a time, in the place of the tag list. */
export function TaggedNotes({ tag }: { tag: string }) {
  const { client, state, generation } = useRpcSession();
  const query = useInfiniteQuery({
    queryKey: ["notes.with_tag", { tag }],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) => client.call("notes.with_tag", { tag, cursor: pageParam }, { signal }),
    getNextPageParam: (page) => page.nextCursor ?? undefined,
    enabled: state === "ready",
    networkMode: "always",
    retry: false,
    meta: { generation },
  });
  const { menuOf, dialog } = useRowMenus();
  const notes = query.data?.pages.flatMap((page) => page.items);
  return (
    <div className={s.scroll}>
      <div className={s.tagHead}>
        <h3>#{tag}</h3>
        <Button size="sm" variant="ghost" onClick={() => useNoteList.setState({ tag: undefined })}>
          태그 목록
        </Button>
      </div>
      {query.error && !query.isFetchNextPageError && (
        <NotesErrorState error={query.error as RpcError} retry={() => void query.refetch()} />
      )}
      {notes && !notes.length && !query.hasNextPage && <NothingFound>이 태그가 붙은 노트가 없습니다.</NothingFound>}
      <ul className={s.results}>
        {notes?.map((note) => (
          <li key={note.path}>
            <NoteRow
              path={note.path}
              title={note.title}
              folder={folderOf(note.path)}
              menuLabel={`${note.title} 메뉴`}
              menu={menuOf(note.path)}
            />
          </li>
        ))}
      </ul>
      {query.hasNextPage && (
        <Button size="sm" disabled={query.isFetchingNextPage} onClick={() => void query.fetchNextPage()}>
          더 보기
        </Button>
      )}
      {query.isFetchNextPageError && (
        <NotesErrorState error={query.error as RpcError} retry={() => void query.fetchNextPage()} />
      )}
      {dialog}
    </div>
  );
}

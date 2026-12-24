import { ChevronDown, ChevronRight, FileText, Folder } from "lucide-react";
import { type DragEvent, type MouseEvent, useEffect, useMemo, useRef, useState } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { EmptyState } from "../../ui";
import { VirtualList } from "../../ui/VirtualList";
import { activePane } from "../../workbench/layout";
import { rowOpener } from "../../workbench/menus";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { createNote } from "./actions";
import { type ListRow, listRows } from "./listRows";
import { NoteRow, noteMenu, RowMenu } from "./NoteRow";
import { NotesErrorState } from "./NotesErrorState";
import { noteMemory, useVaultNotes } from "./noteMemory";
import { fileName, folderOf, joinPath, noteTarget } from "./notePaths";
import s from "./notes.module.css";
import { RenameDialog } from "./RenameDialog";
import { renameNote } from "./renameStatus";
import { type TreeRow, treeRows } from "./treeRows";
import { useLostPaths } from "./useLostPaths";
import { flipped, useNoteList } from "./useNoteList";
import { useNoteTree } from "./useNoteTree";

const DRAG_TYPE = "application/x-devbox-note";
const GROUP_LABEL = { favorites: "즐겨찾기", recent: "최근" } as const;

const rowKey = (row: ListRow) =>
  row.kind === "group"
    ? `group/${row.id}`
    : row.kind === "note"
      ? `${row.group}/${row.path}`
      : row.kind === "tree"
        ? `tree/${row.path}`
        : "more";

/**
 * Favourites, recent notes and the folder tree of the vault, in one list. Dragging a note onto a folder
 * (or the empty area for the root) moves it.
 */
export function NoteTree({ onTemplate }: { onTemplate(folder: string): void }) {
  const { client } = useRpcSession();
  const tree = useNoteTree();
  const { vault, favorites, recent } = useVaultNotes();
  const selected = useWorkbench((state) => {
    const active = activePane(state.layout);
    return active?.kind === "document" && active.root === "vault" ? active.path : undefined;
  });
  const { collapsed, closed, allRecent, folder: chosen, revealed, select } = useNoteList();
  const [renaming, setRenaming] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [startAt, setStartAt] = useState<{ index: number }>();
  const items = tree.data?.items;
  const lost = useLostPaths(tree.data, tree.isFetching, vault, [...favorites, ...recent]);
  const rows = useMemo(
    () =>
      listRows({
        items: items ?? [],
        tree: treeRows(items ?? [], collapsed),
        lost,
        favorites,
        recent,
        closed,
        allRecent,
      }),
    [items, lost, collapsed, favorites, recent, closed, allRecent],
  );

  useEffect(() => {
    if (!items) return;
    const folders = treeRows(items, new Set()).flatMap((row) => (row.dir ? [row.path] : []));
    useNoteList.setState({ folders: new Set(folders) });
  }, [items]);
  useEffect(() => {
    if (!revealed || !items) return;
    const { folder } = revealed;
    const index = folder ? rows.findIndex((row) => row.kind === "tree" && row.dir && row.path === folder) : 0;
    if (index >= 0) setStartAt({ index });
    useNoteList.setState({ revealed: undefined });
  }, [revealed, items, rows]);

  // Opening a note reorders the recent ones, so the second press of a double click can find another row
  // under the pointer: the pair belongs to the note pressed first.
  const pressed = useRef<string>(undefined);
  const firstPress = (event: MouseEvent) => {
    if (event.detail > 1) {
      if (pressed.current) event.stopPropagation();
      return;
    }
    pressed.current = (event.target as Element).closest<HTMLElement>("[data-note]")?.dataset.note;
    if (pressed.current) select(undefined);
  };
  const secondPress = (event: MouseEvent) => {
    if (!pressed.current) return;
    event.stopPropagation();
    openTarget(noteTarget(pressed.current));
  };

  // The panes follow once the daemon moved the note (`documents.moved`).
  const relocate = (from: string, to: string) => {
    if (to !== from) void renameNote(client, from, to);
  };
  const move = (from: string, folder: string) => relocate(from, joinPath(folder, fileName(from)));
  const dropOn = (folder: string) => ({
    onDragOver: (event: DragEvent) => {
      if (!event.dataTransfer.types.includes(DRAG_TYPE)) return;
      event.preventDefault();
      event.stopPropagation();
      setDropTarget(folder);
    },
    onDragLeave: () => setDropTarget((current) => (current === folder ? null : current)),
    onDrop: (event: DragEvent) => {
      const from = event.dataTransfer.getData(DRAG_TYPE);
      setDropTarget(null);
      if (!from) return;
      event.preventDefault();
      event.stopPropagation();
      move(from, folder);
    },
  });
  // Group heads, favourites and recent notes take no drop. Left to bubble, it would move the note to the top.
  const refuse = (event: DragEvent) => {
    if (!event.dataTransfer.types.includes(DRAG_TYPE)) return;
    event.stopPropagation();
    setDropTarget(null);
  };
  const noDrop = {
    onDragEnter: refuse,
    onDragOver: refuse,
    onDrop: (event: DragEvent) => {
      event.preventDefault();
      refuse(event);
    },
  };
  const menuOf = (path: string) =>
    noteMenu({ client, path, vault, favorite: favorites.includes(path), rename: setRenaming });

  const folderMenu = (folder: string) => [
    { label: "여기에 새 노트", onSelect: () => void createNote(client, folder) },
    { label: "여기에 템플릿으로 만들기…", afterClose: true, onSelect: () => onTemplate(folder) },
  ];
  const treeRow = (row: TreeRow) => (
    <div
      className={s.treeRow}
      style={{ paddingLeft: `calc(var(--space-2) + ${row.depth * 14}px)` }}
      data-selected={row.path === selected || (row.dir && row.path === chosen) || undefined}
      data-drop={(row.dir && dropTarget === row.path) || undefined}
      draggable={!row.dir}
      onDragStart={(event) => {
        event.dataTransfer.setData(DRAG_TYPE, row.path);
        event.dataTransfer.effectAllowed = "move";
      }}
      {...dropOn(row.dir ? row.path : folderOf(row.path))}
    >
      <button
        type="button"
        className={s.treeButton}
        aria-current={row.dir ? row.path === chosen || undefined : row.path === selected ? "page" : undefined}
        aria-expanded={row.dir ? !collapsed.has(row.path) : undefined}
        title={row.path}
        data-note={row.dir ? undefined : row.path}
        {...(row.dir
          ? {
              onClick: () => {
                useNoteList.setState({ collapsed: flipped(collapsed, row.path) });
                select(row.path);
              },
            }
          : rowOpener(noteTarget(row.path)))}
      >
        {row.dir ? (
          collapsed.has(row.path) ? (
            <ChevronRight size={14} aria-hidden="true" />
          ) : (
            <ChevronDown size={14} aria-hidden="true" />
          )
        ) : null}
        {row.dir ? <Folder size={14} aria-hidden="true" /> : <FileText size={14} aria-hidden="true" />}
        <span className={s.treeLabel}>{row.label}</span>
      </button>
      <RowMenu label={`${row.label} 메뉴`} items={row.dir ? folderMenu(row.path) : menuOf(row.path)} />
    </div>
  );
  const renderRow = (row: ListRow) => {
    if (row.kind === "tree") return treeRow(row);
    if (row.kind === "note")
      return (
        <NoteRow
          path={row.path}
          title={row.title}
          folder={row.folder}
          gone={row.gone}
          onForget={() => vault && noteMemory.forget(vault, row.path)}
          menuLabel={`${GROUP_LABEL[row.group]} ${row.title} 메뉴`}
          menu={menuOf(row.path)}
          {...noDrop}
        />
      );
    return (
      <div className={s.treeRow} {...noDrop}>
        {row.kind === "group" ? (
          <button
            type="button"
            className={`${s.treeButton} ${s.groupHead}`}
            aria-expanded={row.open}
            onClick={() => useNoteList.setState({ closed: flipped(closed, row.id) })}
          >
            {row.open ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
            {row.label}
          </button>
        ) : (
          <button type="button" className={s.treeButton} onClick={() => useNoteList.setState({ allRecent: true })}>
            더 보기
          </button>
        )}
      </div>
    );
  };
  if (tree.error) return <NotesErrorState error={tree.error} retry={() => void tree.refetch()} />;
  if (tree.data && !tree.data.incomplete && !rows.length)
    return <EmptyState title="노트가 없습니다" body="새 노트를 만들거나 일일 기록을 열어 시작하세요." />;
  return (
    <div
      className={s.tree}
      data-drop={dropTarget === "" || undefined}
      {...dropOn("")}
      onClickCapture={firstPress}
      onDoubleClickCapture={secondPress}
      onClick={(event) => {
        // A press on empty space. Menus and dialogs, drawn elsewhere, send their clicks here too.
        const target = event.target as Element;
        if (event.currentTarget.contains(target) && !target.closest("button")) select(undefined);
      }}
    >
      {tree.data?.truncated && <p className={s.notice}>노트가 많아 앞의 20,000개만 보입니다.</p>}
      {tree.data?.incomplete && <p className={s.notice}>노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.</p>}
      <VirtualList
        items={rows}
        renderItem={renderRow}
        itemKey={rowKey}
        startAt={startAt}
        label="노트 목록"
        rowHeight={28}
      />
      <RenameDialog path={renaming} onClose={() => setRenaming(null)} onRename={relocate} />
    </div>
  );
}

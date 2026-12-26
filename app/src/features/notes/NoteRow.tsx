import { Ellipsis, FileText } from "lucide-react";
import { type DOMAttributes, useId, useState } from "react";
import type { RpcClient } from "../../rpc/client";
import type { NoteHit } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Menu, type MenuItem } from "../../ui";
import { Marked } from "../../ui/Marked";
import { openItems, rowOpener } from "../../workbench/menus";
import { setFavorite } from "./actions";
import { useVaultNotes } from "./noteMemory";
import { noteTarget } from "./notePaths";
import { openNoteResult } from "./notePlace";
import s from "./notes.module.css";
import { openNotePopout } from "./openNoteWindow";
import { RenameDialog } from "./RenameDialog";
import { renameNote } from "./renameStatus";
import { moveToTrash } from "./trash";

/** The menu of a note in any list of notes. */
function noteMenu({
  client,
  path,
  vault,
  favorite,
  rename,
}: {
  client: RpcClient;
  path: string;
  vault: string | undefined;
  favorite: boolean;
  rename(path: string): void;
}): MenuItem[] {
  return [
    { label: "이름 바꾸기", onSelect: () => rename(path), afterClose: true },
    {
      label: favorite ? "즐겨찾기에서 빼기" : "즐겨찾기에 추가",
      disabled: !vault,
      onSelect: () => vault && setFavorite(vault, path, !favorite),
    },
    ...openItems(noteTarget(path)),
    { label: "새 창으로 열기", onSelect: () => void openNotePopout(path) },
    { label: "휴지통으로 옮기기", danger: true, onSelect: () => void moveToTrash(client, path) },
  ];
}

/** {@link noteMenu} for the rows of a list, with the dialog its renaming opens. */
export function useRowMenus() {
  const { client } = useRpcSession();
  const { vault, favorites } = useVaultNotes();
  const [renaming, setRenaming] = useState<string | null>(null);
  // The panes follow once the daemon moved the note (`documents.moved`).
  const relocate = (from: string, to: string) => {
    if (to !== from) void renameNote(client, from, to);
  };
  return {
    relocate,
    menuOf: (path: string) =>
      noteMenu({ client, path, vault, favorite: favorites.includes(path), rename: setRenaming }),
    dialog: <RenameDialog path={renaming} onClose={() => setRenaming(null)} onRename={relocate} />,
  };
}

export function RowMenu({ label, items }: { label: string; items: MenuItem[] }) {
  return (
    <Menu
      trigger={
        <Button size="sm" variant="ghost" aria-label={label} className={s.rowMenu}>
          <Ellipsis size={14} aria-hidden="true" />
        </Button>
      }
      items={items}
    />
  );
}

/** A note outside the folder tree: its title, and the folder it is in. */
export function NoteRow({
  path,
  title,
  folder,
  menuLabel,
  menu,
  snippet,
  hit,
  gone,
  onForget,
  onChoose,
  chosen,
  ...drag
}: {
  path: string;
  title: string;
  folder: string;
  menuLabel?: string;
  menu?: MenuItem[];
  /** A second line under the title. */
  snippet?: string;
  hit?: NoteHit;
  /** The file is not there: nothing opens, and no other note stands in for it. */
  gone?: boolean;
  onForget?: () => void;
  /** The row is a choice: pressing it calls this instead of opening the note, and it has no menu. */
  onChoose?: () => void;
  /** With `onChoose`: this row is the one chosen. */
  chosen?: boolean;
} & Pick<DOMAttributes<HTMLDivElement>, "onDragEnter" | "onDragOver" | "onDrop">) {
  const lost = useId();
  const second = useId();
  const where = folder || "보관함";
  const open = rowOpener(noteTarget(path));
  if (hit) {
    open.onClick = () => openNoteResult(hit, "visible");
    if (hit.found) open.onDoubleClick = () => openNoteResult(hit, "tab");
  }
  return (
    <div
      className={`${s.treeRow} ${s.noteRow}`}
      data-gone={gone || undefined}
      data-selected={chosen || undefined}
      {...drag}
    >
      <button
        type="button"
        className={s.treeButton}
        aria-label={`${title} ${where}`}
        aria-disabled={gone || undefined}
        aria-pressed={chosen}
        aria-describedby={gone ? lost : snippet ? second : undefined}
        title={path}
        data-note={gone || onChoose ? undefined : path}
        {...(gone ? {} : onChoose ? { onClick: onChoose } : open)}
      >
        <FileText size={14} aria-hidden="true" />
        <span className={s.treeLabel}>
          <Marked text={title} ranges={hit?.titleRangesUtf16} />
        </span>
        {gone && (
          <span id={lost} className={s.lost}>
            찾을 수 없음
          </span>
        )}
        <span className={s.where}>{where}</span>
        {snippet && (
          <span id={second} className={s.snippet}>
            <Marked text={snippet} ranges={hit?.rangesUtf16} />
          </span>
        )}
      </button>
      {gone ? (
        <Button size="sm" variant="ghost" onClick={onForget}>
          목록에서 빼기
        </Button>
      ) : (
        menu && <RowMenu label={menuLabel ?? title} items={menu} />
      )}
    </div>
  );
}

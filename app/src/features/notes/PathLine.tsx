import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button, Menu, type MenuItem } from "../../ui";
import { goSection } from "../../workbench/history";
import { fileName, folderOf, stem } from "./notePaths";
import s from "./notes.module.css";
import { useNoteList } from "./useNoteList";

/** Notes a folder's menu holds at most; the list has them all. */
const MAX_ITEMS = 100;

interface Note {
  path: string;
  title: string;
}
const label = (note: Note) => note.title.trim() || stem(note.path);

function showInList(folder: string) {
  goSection("/notes");
  useNoteList.getState().reveal(folder);
}

function Folder({
  folder,
  path,
  notes,
  popout,
  onOpen,
}: {
  folder: string;
  path: string;
  notes: readonly Note[];
  popout: boolean;
  onOpen(path: string): void;
}) {
  const items = (): MenuItem[] => {
    // The order of the tree.
    const here = notes
      .filter((note) => folderOf(note.path) === folder)
      .sort((a, b) => fileName(a.path).localeCompare(fileName(b.path)))
      .slice(0, MAX_ITEMS);
    const list: MenuItem[] = here.map((note) => ({
      key: note.path,
      label: label(note),
      current: note.path === path,
      // After the menu gave the focus back, so that the opened note keeps it.
      afterClose: true,
      onSelect: () => onOpen(note.path),
    }));
    if (!here.length) list.push({ label: "이 폴더에는 노트가 없습니다.", disabled: true, onSelect: () => {} });
    if (!popout) list.push({ label: "폴더 목록에서 보기", afterClose: true, onSelect: () => showInList(folder) });
    return list;
  };
  const [open, setOpen] = useState(false);
  return (
    <Menu
      open={open}
      onOpenChange={setOpen}
      trigger={
        <Button size="sm" variant="ghost">
          {folder ? fileName(folder) : "보관함"}
        </Button>
      }
      items={open ? items() : []}
    />
  );
}

/**
 * Where the note is: the vault, its folders and its title. A folder's button lists its notes. When the
 * line does not fit, the folders between the vault and the last one become "…".
 */
export function PathLine({
  path,
  title,
  notes,
  popout,
  onOpen,
  locked,
  onSubPage,
  onRelated,
}: {
  path: string;
  title: string;
  notes: readonly Note[];
  popout: boolean;
  onOpen(path: string): void;
  /** Why no link can be put in now: [관련 작업 연결] and [하위 페이지 추가] are off. */
  locked?: string;
  onSubPage(): void;
  onRelated(): void;
}) {
  const parts = folderOf(path).split("/").filter(Boolean);
  const folders = ["", ...parts.map((_, i) => parts.slice(0, i + 1).join("/"))];
  const middle = folders.length - 2;
  const line = useRef<HTMLElement>(null);
  // What the whole line needs, read while it is shown whole.
  const needed = useRef(0);
  const [short, setShort] = useState(false);
  const [asked, setAsked] = useState(false);
  useLayoutEffect(() => {
    const node = line.current;
    if (!node || middle < 1 || asked) return;
    const measure = () => {
      if (!short) needed.current = node.scrollWidth;
      setShort(node.clientWidth > 0 && node.clientWidth < needed.current);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [short, asked, middle]);
  const folded = short && !asked;
  // The pressed "…" is gone: the first folder it stood for takes the focus.
  useEffect(() => {
    if (asked) line.current?.querySelectorAll("button")[1]?.focus();
  }, [asked]);
  return (
    <nav
      ref={line}
      className={s.pathLine}
      aria-label="노트 경로"
      data-whole={(!folded && !asked) || undefined}
      data-wrap={asked || undefined}
    >
      {folders.map((folder, index) => {
        const hidden = folded && index > 0 && index <= middle;
        if (hidden && index > 1) return null;
        return (
          <Fragment key={folder}>
            {hidden ? (
              <Button size="sm" variant="ghost" aria-label="줄인 폴더 보기" onClick={() => setAsked(true)}>
                …
              </Button>
            ) : (
              <Folder folder={folder} path={path} notes={notes} popout={popout} onOpen={onOpen} />
            )}
            <span aria-hidden="true">/</span>
          </Fragment>
        );
      })}
      <span className={s.pathTitle}>{title}</span>
      <Button size="sm" variant="ghost" className={s.pathEnd} disabled={!!locked} title={locked} onClick={onSubPage}>
        하위 페이지 추가
      </Button>
      <Button size="sm" variant="ghost" disabled={!!locked} title={locked} onClick={onRelated}>
        관련 작업 연결
      </Button>
    </nav>
  );
}

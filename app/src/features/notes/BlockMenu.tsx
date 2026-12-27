import type { EditorView } from "@codemirror/view";
import { type Ref, useEffect, useImperativeHandle, useRef, useState } from "react";
import { Menu, type MenuItem, useToasts } from "../../ui";
import { useBlockMenuAsk } from "./blockRequests";
import { openBlockMenu } from "./editor/blockKeys";
import { openInsertHere } from "./editor/slash";

export interface BlockMenuRef {
  /** `at`: a point of the screen. */
  open(at: { x: number; y: number }, items: MenuItem[], label?: string): void;
}

/** The menu of a block of the note `path`. Its handle, the menu key and the palette open the same one. */
export function BlockMenu({
  ref,
  path,
  view,
}: {
  ref: Ref<BlockMenuRef>;
  path: string;
  view(): EditorView | undefined;
}) {
  const [menu, setMenu] = useState({ open: false, at: { x: 0, y: 0 }, items: [] as MenuItem[], label: "블록 메뉴" });
  useImperativeHandle(
    ref,
    () => ({ open: (at, items, label = "블록 메뉴") => setMenu({ open: true, at, items, label }) }),
    [],
  );
  const editor = useRef(view);
  useEffect(() => {
    editor.current = view;
  });
  const asked = useBlockMenuAsk((state) => state.path === path);
  useEffect(() => {
    if (!asked) return;
    const { insert } = useBlockMenuAsk.getState();
    useBlockMenuAsk.setState({ path: undefined });
    const shown = editor.current();
    if (insert) shown && openInsertHere(shown);
    else if (shown && !openBlockMenu(shown))
      useToasts.getState().push({ tone: "warn", title: "빈 줄에는 블록이 없습니다. 커서를 블록에 두고 다시 여세요." });
  }, [asked]);
  // Always mounted: the menu must see the key that opens it to start on its first item.
  return (
    <Menu
      label={menu.label}
      open={menu.open}
      at={menu.at}
      items={menu.items}
      onOpenChange={(open) => setMenu((now) => ({ ...now, open }))}
      onCloseFocus={() => editor.current()?.focus()}
    />
  );
}

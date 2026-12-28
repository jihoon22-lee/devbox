import { language } from "@codemirror/language";
import type { EditorView } from "@codemirror/view";
import { type Ref, useEffect, useImperativeHandle, useState } from "react";
import { Menu, type MenuItem, useToasts } from "../../ui";
import { useBlockMenuAsk, whyNoBlockMenu } from "./blockRequests";
import { openBlockMenu } from "./editor/blockKeys";
import { openInsertHere } from "./editor/slash";
import { WAIT_FOR_EDITOR } from "./noteRequest";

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
  // Let the palette close and the pane take focus first. Keep the request with this editor only.
  const [asked, setAsked] = useState<{ path: string; editor: EditorView; action: "menu" | "insert" }>();
  useBlockMenuAsk(path, (action) => {
    const editor = view();
    if (editor) setAsked({ path, editor, action });
  });
  useEffect(() => {
    if (!asked) return;
    setAsked(undefined);
    const shown = view();
    if (asked.path !== path || shown !== asked.editor || whyNoBlockMenu(path) || shown.state.readOnly) return;
    if (!shown.state.facet(language)) useToasts.getState().push({ tone: "warn", title: WAIT_FOR_EDITOR });
    else if (asked.action === "insert") openInsertHere(shown);
    else if (!openBlockMenu(shown))
      useToasts.getState().push({ tone: "warn", title: "빈 줄에는 블록이 없습니다. 커서를 블록에 두고 다시 여세요." });
  }, [asked, path, view]);
  // Always mounted: the menu must see the key that opens it to start on its first item.
  return (
    <Menu
      label={menu.label}
      open={menu.open}
      at={menu.at}
      items={menu.items}
      onOpenChange={(open) => setMenu((now) => ({ ...now, open }))}
      onCloseFocus={() => view()?.focus()}
    />
  );
}

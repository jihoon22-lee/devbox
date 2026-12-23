import { type KeyboardEvent, type MouseEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { Menu, type MenuItem } from "../ui";
import { useWorkbench } from "./store";

/** For a menu whose opener is gone: the tab that is active now takes the focus. */
export function focusActiveTab(): void {
  // A pane or a shell that came to the front while the menu was open keeps the focus.
  const held = document.activeElement;
  if (held && held !== document.body) return;
  const { active } = useWorkbench.getState().layout;
  document.querySelector<HTMLElement>(`[data-tab-id="${active}"]`)?.focus({ preventScroll: true });
}

/**
 * One menu for many places, opened by the right button, Shift+F10 or the menu key. `back` is where
 * the focus goes when it closes; without it, where it was when the menu opened.
 */
export function useContextMenu(items: (id: string) => MenuItem[], back?: (id: string) => HTMLElement | undefined) {
  const [menu, setMenu] = useState({ id: "", at: { x: 0, y: 0 }, open: false });
  const opener = useRef<Element | null>(null);
  // The items follow the layout while the menu is open.
  useWorkbench((state) => (menu.open ? state.layout : undefined));
  const show = (id: string, x: number, y: number) => {
    opener.current = document.activeElement;
    setMenu({ id, at: { x, y }, open: true });
  };
  const handlers = {
    onContextMenu(id: string, event: MouseEvent) {
      event.preventDefault();
      show(id, event.clientX, event.clientY);
    },
    /** Returns whether the key was one that opens the menu. It opens under `anchor`. */
    onKeyDown(id: string, event: KeyboardEvent, anchor?: Element | null) {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return false;
      event.preventDefault();
      const rect = (anchor ?? (event.target as Element)).getBoundingClientRect();
      show(id, rect.left, rect.bottom);
      return true;
    },
  };
  const list = menu.open ? items(menu.id) : [];
  // What the menu was for is gone: no empty box stays.
  const emptied = menu.open && !list.length;
  useEffect(() => {
    if (emptied) setMenu((now) => ({ ...now, open: false }));
  }, [emptied]);
  // Always mounted: the menu must see the key that opens it to start on its first item.
  const element: ReactNode = (
    <Menu
      open={menu.open && !emptied}
      at={menu.at}
      onOpenChange={(open) => setMenu((now) => ({ ...now, open }))}
      items={list}
      onCloseFocus={() => {
        const node = back?.(menu.id) ?? opener.current;
        if (node instanceof HTMLElement && node.isConnected) return node.focus({ preventScroll: true });
        focusActiveTab();
      }}
    />
  );
  return { ...handlers, element };
}

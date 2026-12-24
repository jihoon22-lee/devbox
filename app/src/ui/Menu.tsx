import * as M from "@radix-ui/react-dropdown-menu";
import { type ReactNode, useRef } from "react";
import { createPortal } from "react-dom";
import { Kbd } from "./Kbd";
import s from "./Menu.module.css";

export interface MenuItem {
  label: string;
  /** Tells items of one label apart. */
  key?: string;
  /** Marks the item that stands for what is shown now. */
  current?: boolean;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
  shortcut?: string[];
  afterClose?: boolean;
}
export function Menu({
  trigger,
  items,
  onCloseFocus,
  onOpenChange,
  open,
  at,
}: {
  /** Not used with `at`. */
  trigger?: ReactNode;
  items: MenuItem[];
  onCloseFocus?: () => void;
  onOpenChange?: (open: boolean) => void;
  open?: boolean;
  /** Opens at a pressed point (`clientX`, `clientY`) instead of at a trigger. */
  at?: { x: number; y: number };
}) {
  const afterClose = useRef<(() => void) | undefined>(undefined);
  // An element's place is in CSS pixels, which the UI scale stretches; a pointer's is not.
  const scale = Number(document.documentElement.style.zoom) || 1;
  return (
    <M.Root open={open} onOpenChange={onOpenChange}>
      {at ? (
        createPortal(
          <M.Trigger asChild>
            <button
              type="button"
              aria-label="메뉴"
              aria-hidden="true"
              tabIndex={-1}
              data-menu-point=""
              className={s.point}
              style={{ left: at.x / scale, top: at.y / scale }}
            />
          </M.Trigger>,
          document.body,
        )
      ) : (
        <M.Trigger asChild>{trigger}</M.Trigger>
      )}
      <M.Portal>
        <M.Content
          className={s.content}
          sideOffset={at ? 0 : 4}
          align={at ? "start" : "end"}
          // The menu key must not bring up the browser's own menu over this one.
          onContextMenu={(event) => event.preventDefault()}
          onCloseAutoFocus={(event) => {
            // The point is no place to come back to.
            if (onCloseFocus || at) event.preventDefault();
            onCloseFocus?.();
            const action = afterClose.current;
            afterClose.current = undefined;
            if (action) {
              // Restore trigger focus and release this scope before another takes focus.
              queueMicrotask(action);
            }
          }}
        >
          {items.map((item) => (
            <M.Item
              key={item.key ?? item.label}
              aria-current={item.current ? "page" : undefined}
              className={s.item}
              data-danger={item.danger || undefined}
              disabled={item.disabled}
              onSelect={() => {
                if (item.afterClose) afterClose.current = item.onSelect;
                else item.onSelect();
              }}
            >
              <span>{item.label}</span>
              {item.shortcut && <Kbd keys={item.shortcut} />}
            </M.Item>
          ))}
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}

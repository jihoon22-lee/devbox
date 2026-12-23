import * as M from "@radix-ui/react-dropdown-menu";
import { type ReactNode, useRef } from "react";
import { Kbd } from "./Kbd";
import s from "./Menu.module.css";

export interface MenuItem {
  label: string;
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
}: {
  trigger: ReactNode;
  items: MenuItem[];
  onCloseFocus?: () => void;
  onOpenChange?: (open: boolean) => void;
}) {
  const afterClose = useRef<(() => void) | undefined>(undefined);
  return (
    <M.Root onOpenChange={onOpenChange}>
      <M.Trigger asChild>{trigger}</M.Trigger>
      <M.Portal>
        <M.Content
          className={s.content}
          sideOffset={4}
          align="end"
          onCloseAutoFocus={(event) => {
            if (onCloseFocus) {
              event.preventDefault();
              onCloseFocus();
            }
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
              key={item.label}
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

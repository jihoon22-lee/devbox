import * as M from "@radix-ui/react-dropdown-menu";
import { ChevronRight } from "lucide-react";
import { type MouseEvent, type ReactNode, useRef } from "react";
import { createPortal } from "react-dom";
import { Kbd } from "./Kbd";
import s from "./Menu.module.css";

export interface MenuItem {
  /** Where two labels may be the same. */
  id?: string;
  label: string;
  /** Small, under the label. */
  note?: string;
  description?: string;
  /** Tells items of one label apart. */
  key?: string;
  /** Marks the item that stands for what is shown now. */
  current?: boolean;
  /** Not called for an item with `items`. */
  onSelect: () => void;
  /** A menu of its own, which the item opens. */
  items?: MenuItem[];
  danger?: boolean;
  disabled?: boolean;
  shortcut?: string[];
  afterClose?: boolean;
  /** The menu stays open, and shows what comes of it. */
  stay?: boolean;
}
/** The menu key must not bring up the browser's own menu over this one. */
const keepOff = (event: MouseEvent) => event.preventDefault();

function Items({ items, onChoose }: { items: MenuItem[]; onChoose: (item: MenuItem) => void }) {
  return items.map((item) =>
    item.items ? (
      <M.Sub key={item.key ?? item.id ?? item.label}>
        <M.SubTrigger className={s.item} disabled={item.disabled}>
          <span>{item.label}</span>
          <ChevronRight size={14} aria-hidden="true" />
        </M.SubTrigger>
        <M.Portal>
          <M.SubContent className={s.content} onContextMenu={keepOff}>
            <Items items={item.items} onChoose={onChoose} />
          </M.SubContent>
        </M.Portal>
      </M.Sub>
    ) : (
      <M.Item
        key={item.key ?? item.id ?? item.label}
        aria-label={item.description ? item.label : undefined}
        aria-description={item.description}
        aria-current={item.current ? "page" : undefined}
        className={s.item}
        data-danger={item.danger || undefined}
        disabled={item.disabled}
        onSelect={(event) => {
          if (item.stay) event.preventDefault();
          onChoose(item);
        }}
      >
        {item.note === undefined ? (
          <span>{item.label}</span>
        ) : (
          <span className={s.words}>
            {item.label} <span className={s.note}>{item.note}</span>
          </span>
        )}
        {item.description && <small>{item.description}</small>}
        {item.shortcut && <Kbd keys={item.shortcut} />}
      </M.Item>
    ),
  );
}

export function Menu({
  trigger,
  label,
  items,
  onCloseFocus,
  onOpenChange,
  open,
  at,
}: {
  /** Not used with `at`. */
  trigger?: ReactNode;
  /** The name of the list. Without it the list has the name of its trigger. */
  label?: string;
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
          {...(label && { "aria-label": label, "aria-labelledby": undefined })}
          onContextMenu={keepOff}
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
          <Items
            items={items}
            onChoose={(item) => {
              if (item.afterClose) afterClose.current = item.onSelect;
              else item.onSelect();
            }}
          />
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}

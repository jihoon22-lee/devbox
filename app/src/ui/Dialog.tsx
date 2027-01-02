import * as D from "@radix-ui/react-dialog";
import {
  type ComponentPropsWithoutRef,
  createContext,
  type ReactNode,
  type RefObject,
  useContext,
  useEffect,
  useRef,
} from "react";
import s from "./Dialog.module.css";

// Portals are outside their parent in the DOM. Nested reviews must inherit
// the same input lock as the editor that opened them.
export const DialogInputGuard = createContext<Pick<
  ComponentPropsWithoutRef<typeof D.Content>,
  "inert" | "onClickCapture" | "onChangeCapture" | "onCompositionStartCapture" | "onCompositionEndCapture"
> | null>(null);

function restoreDialogFocus(
  previousFocus: RefObject<HTMLElement | null>,
  contentRef: RefObject<HTMLDivElement | null>,
) {
  const previous = previousFocus.current;
  // A palette command can remove the originating control while navigating.
  const target =
    previous?.isConnected && previous !== document.body
      ? previous
      : document.querySelector<HTMLElement>("main[tabindex='-1']");
  previousFocus.current = null;
  if (!target?.isConnected) return;
  const otherDialogs = Array.from(document.querySelectorAll("[data-dialog-content]")).filter(
    (dialog) => dialog !== contentRef.current,
  );
  // Keep focus inside a newly opened modal dialog, while still restoring focus into a parent dialog.
  if (otherDialogs.some((dialog) => !dialog.contains(target))) return;
  const active = document.activeElement;
  if (active && active !== document.body && active.isConnected && !contentRef.current?.contains(active)) return;
  target.focus({ preventScroll: true });
}

export function Dialog(props: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
  title: string;
  description?: string;
  children?: ReactNode;
  footer?: ReactNode;
  width?: number;
  contentId?: string;
  onOpenAutoFocus?: ComponentPropsWithoutRef<typeof D.Content>["onOpenAutoFocus"];
  onCloseAutoFocus?: ComponentPropsWithoutRef<typeof D.Content>["onCloseAutoFocus"];
  onEscapeKeyDown?: ComponentPropsWithoutRef<typeof D.Content>["onEscapeKeyDown"];
}) {
  const guard = useContext(DialogInputGuard);
  const previousFocus = useRef<HTMLElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const openRef = useRef(props.open);
  openRef.current = props.open;
  const hasCustomCloseFocus = useRef(Boolean(props.onCloseAutoFocus));
  hasCustomCloseFocus.current = Boolean(props.onCloseAutoFocus);

  useEffect(() => {
    return () => {
      // Only restore on real unmount (not StrictMode simulated effect teardown where content stays connected)
      // and never bypass a caller's custom onCloseAutoFocus handler.
      if (openRef.current && !contentRef.current?.isConnected && !hasCustomCloseFocus.current) {
        restoreDialogFocus(previousFocus, contentRef);
      }
    };
  }, []);

  return (
    <D.Root open={props.open} onOpenChange={guard?.inert ? undefined : props.onOpenChange}>
      <D.Portal>
        <D.Overlay data-dialog-overlay="" className={s.overlay} />
        <D.Content
          {...guard}
          ref={contentRef}
          data-dialog-content=""
          {...(props.contentId ? { id: props.contentId } : {})}
          className={s.content}
          style={{ width: props.width ?? 480 }}
          onEscapeKeyDown={props.onEscapeKeyDown}
          onOpenAutoFocus={(event) => {
            const active = document.activeElement;
            if (active instanceof HTMLElement && !contentRef.current?.contains(active)) {
              previousFocus.current = active;
            }
            props.onOpenAutoFocus?.(event);
          }}
          onCloseAutoFocus={(event) => {
            props.onCloseAutoFocus?.(event);
            if (event.defaultPrevented) {
              previousFocus.current = null;
              return;
            }
            event.preventDefault();
            restoreDialogFocus(previousFocus, contentRef);
          }}
          {...(props.description ? {} : { "aria-describedby": undefined })}
        >
          <D.Title className={s.title}>{props.title}</D.Title>
          <div className={s.body} data-dialog-body="">
            {props.description && <D.Description className={s.description}>{props.description}</D.Description>}
            {props.children}
          </div>
          {props.footer && <div className={s.footer}>{props.footer}</div>}
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

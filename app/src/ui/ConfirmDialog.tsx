import { type KeyboardEventHandler, type ReactNode, useLayoutEffect, useRef } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";

export function ConfirmDialog(props: {
  open: boolean;
  title: string;
  body: string;
  confirmLabel: string;
  tone?: "danger" | "primary";
  disabled?: boolean;
  confirmPending?: boolean;
  onActionKeyDown?: KeyboardEventHandler<HTMLButtonElement>;
  /** Shown as unusable while a sent request cannot be taken back; it keeps the focus. */
  cancelDisabled?: boolean;
  /** Raising this asks again in the same dialog: the focus goes back to [취소]. */
  focusCancel?: number;
  children?: ReactNode;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  // The renewed confirmation must never be painted with the action still focused.
  useLayoutEffect(() => {
    if (props.focusCancel) cancel.current?.focus({ preventScroll: true });
  }, [props.focusCancel]);
  return (
    <Dialog
      open={props.open}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus({ preventScroll: true });
      }}
      onOpenChange={(o) => !o && props.onCancel()}
      title={props.title}
      description={props.body}
      footer={
        <>
          <Button
            onKeyDown={props.onActionKeyDown}
            ref={cancel}
            aria-disabled={props.cancelDisabled || undefined}
            onClick={props.onCancel}
          >
            취소
          </Button>
          <Button
            onKeyDown={props.onActionKeyDown}
            variant={props.tone === "primary" ? "primary" : "danger"}
            aria-disabled={props.confirmPending || undefined}
            disabled={!props.confirmPending && props.disabled}
            onClick={props.confirmPending ? undefined : props.onConfirm}
          >
            {props.confirmLabel}
          </Button>
        </>
      }
    >
      {props.children}
    </Dialog>
  );
}

import { useLayoutEffect, useRef } from "react";
import { Button, type ButtonProps } from "../../../ui/Button";

/** For a button that may go away: its focus goes to its row. `stay`: without scrolling there. */
export function useLeavingButton(stay = false) {
  const button = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const el = button.current;
    // Runs while the old button is still in the document.
    return () => {
      if (el && document.activeElement === el) el.closest<HTMLElement>("[data-row]")?.focus({ preventScroll: stay });
    };
  }, [stay]);
  return button;
}

/**
 * A button of a request's card. It is keyed by what the card shows, so that a key being held or a
 * focus does not reach the next one: the focus goes to the row instead.
 */
export function CardButton({
  off,
  waits,
  onClick,
  ...props
}: Omit<ButtonProps, "ref" | "size" | "onKeyDown" | "disabled" | "onClick"> & {
  /** Presses are ignored. Not `disabled`, which takes the focus away. */
  off?: boolean;
  /** Looks as `off`: what a press does now is for `onClick` to say. */
  waits?: boolean;
  onClick(): void;
}) {
  const button = useLeavingButton();
  return (
    <Button
      {...props}
      ref={button}
      size="sm"
      aria-disabled={off || waits || undefined}
      onClick={() => {
        if (!off) onClick();
      }}
      // A held Enter clicks again and again.
      onKeyDown={(event) => {
        if (event.repeat) event.preventDefault();
      }}
    />
  );
}

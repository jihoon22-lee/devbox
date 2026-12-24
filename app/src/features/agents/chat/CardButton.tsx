import { useLayoutEffect, useRef } from "react";
import { Button, type ButtonProps } from "../../../ui/Button";

/**
 * A button of a request's card. It is keyed by what the card shows, so that a key being held or a
 * focus does not reach the next one: the focus goes to the row instead.
 */
export function CardButton({
  off,
  onClick,
  ...props
}: Omit<ButtonProps, "ref" | "size" | "onKeyDown" | "disabled" | "onClick"> & {
  /** Presses are ignored. Not `disabled`, which takes the focus away. */
  off?: boolean;
  onClick(): void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const el = button.current;
    // Runs while the old button is still in the document.
    return () => {
      if (el && document.activeElement === el) el.closest<HTMLElement>("[data-position]")?.focus();
    };
  }, []);
  return (
    <Button
      {...props}
      ref={button}
      size="sm"
      aria-disabled={off || undefined}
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

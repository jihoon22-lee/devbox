import { createContext, type ReactNode, useContext, useLayoutEffect, useRef } from "react";
import { Button, type ButtonProps } from "../../../ui/Button";
import { ignoreHeld } from "./useHeadSaid";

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

/** Shows what was left out, and goes away once nothing is. The list keeps the place of what is read. */
export function MoreButton({ onClick, children }: { onClick(): void; children: ReactNode }): ReactNode {
  const button = useLeavingButton(true);
  return (
    <Button ref={button} size="sm" data-more onClick={onClick}>
      {children}
    </Button>
  );
}

/** What the ids of a card's title and of what it is about begin with. */
export const AskedContext = createContext<string | undefined>(undefined);
/** Of the row and of each button: two open cards have the same buttons. */
export const askedBy = (id: string) => `${id}title ${id}what`;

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
  const asked = useContext(AskedContext);
  return (
    <Button
      {...props}
      ref={button}
      aria-describedby={asked && askedBy(asked)}
      size="sm"
      aria-disabled={off || waits || undefined}
      onClick={() => {
        if (!off) onClick();
      }}
      onKeyDown={ignoreHeld}
    />
  );
}

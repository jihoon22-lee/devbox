import { createContext, useContext, useLayoutEffect, useRef } from "react";
import { Button, type ButtonProps } from "../../../ui/Button";
import { composing } from "../../../workbench/input";

/** Goes to where the next instruction is written. */
export const ToComposerContext = createContext<() => void>(() => {});

/** A button that goes away with what it is for. If it had the focus, the composer gets it. */
export function PassingButton({
  off,
  onClick,
  ...props
}: Omit<ButtonProps, "ref" | "disabled" | "onClick"> & {
  /** Presses are ignored. Not `disabled`, which takes the focus away. */
  off?: boolean;
  onClick(): void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const toComposer = useContext(ToComposerContext);
  useLayoutEffect(() => {
    const el = button.current;
    // Runs while the button is still in the document.
    return () => {
      if (el && document.activeElement === el && !composing()) toComposer();
    };
  }, [toComposer]);
  return <Button {...props} ref={button} aria-disabled={off || undefined} onClick={() => !off && onClick()} />;
}

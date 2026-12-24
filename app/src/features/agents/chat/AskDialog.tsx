import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { Button, Dialog } from "../../../ui";
import s from "./Chat.module.css";
import { useStillness } from "./useStillness";

/** One way to go on. */
interface Yes {
  /** Apart from the others of the dialog. */
  key: string;
  label: string;
  variant?: "primary" | "danger";
  press: () => void;
}

/** The Enter that sent the request, or answered the question before, may still be down. */
const ignoreHeld = (event: KeyboardEvent) => {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
};

/**
 * A question before a request goes out. Such dialogs follow each other in one place, so a press goes on only
 * where the button has stood for a while.
 */
export function AskDialog({
  title,
  description,
  yes,
  round,
  busy,
  onCancel,
  children,
}: {
  title: string;
  description?: string;
  yes: Yes[];
  /** Raised, it asks again in the same dialog. */
  round: number;
  /** The answer is on its way. */
  busy: boolean;
  onCancel: () => void;
  children?: ReactNode;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const focusCancel = () => cancel.current?.focus({ preventScroll: true });
  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` is what asks again.
  useEffect(focusCancel, [round]);
  const box = useRef<HTMLDivElement>(null);
  const { still, waits } = useStillness(box);
  // biome-ignore lint/correctness/useExhaustiveDependencies: Asked again, it is read again.
  useLayoutEffect(() => still.again(), [still, round]);
  // The request is already sent: its answer would be hidden by closing now.
  const leave = () => !busy && onCancel();
  const press = (way: Yes) => {
    if (busy) return;
    if (still.stood(way.key)) way.press();
    // The press was meant for what stood here before. Nor may the next Enter say yes.
    else focusCancel();
  };
  return (
    <Dialog
      open
      title={title}
      description={description}
      onOpenChange={(open) => !open && leave()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        focusCancel();
      }}
      footer={
        <div ref={box} className={s.buttons}>
          <Button ref={cancel} aria-disabled={busy || undefined} onKeyDown={ignoreHeld} onClick={leave}>
            취소
          </Button>
          {yes.map((way) => (
            <Button
              key={way.key}
              variant={way.variant}
              data-allow={way.key}
              // Not `disabled`, which takes the focus away.
              aria-disabled={busy || waits || undefined}
              onKeyDown={ignoreHeld}
              onClick={() => press(way)}
            >
              {way.label}
            </Button>
          ))}
        </div>
      }
    >
      {children}
    </Dialog>
  );
}

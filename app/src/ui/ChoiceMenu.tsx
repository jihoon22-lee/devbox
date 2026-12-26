import * as M from "@radix-ui/react-dropdown-menu";
import { Check } from "lucide-react";
import { type KeyboardEvent, type ReactElement, type ReactNode, useId } from "react";
import s from "./ChoiceMenu.module.css";

export interface Choice {
  /** `null`: the tool's own setting. */
  value: string | null;
  label: string;
  /** Under the name. */
  note?: string;
  /** Small, beside the name. */
  mark?: string;
  disabled?: boolean;
}

/** The key that opened the list is still down when the first item has the focus. */
const ignoreHeld = (event: KeyboardEvent) => {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
};

/** A list to choose one from. */
export function ChoiceMenu({
  trigger,
  label,
  choices,
  value,
  onChoose,
  message,
}: {
  trigger: ReactElement;
  label: string;
  choices: Choice[];
  value: string | null;
  /** Not called for the one that is chosen already. */
  onChoose(value: string | null): void;
  /** Above the list. Without choices there is only this. */
  message?: string;
}): ReactNode {
  const id = useId();
  const chosen = choices.findIndex((choice) => choice.value === value);
  const choose = (at: string) => {
    const choice = choices[Number(at)];
    if (choice && !choice.disabled && Number(at) !== chosen) onChoose(choice.value);
  };
  return (
    <M.Root>
      <M.Trigger asChild onKeyDown={ignoreHeld}>
        {trigger}
      </M.Trigger>
      <M.Portal>
        <M.Content
          className={s.content}
          align="start"
          sideOffset={4}
          collisionPadding={8}
          aria-label={label}
          // Radix names the list by its trigger, which goes before `aria-label`.
          aria-labelledby={undefined}
          aria-describedby={message ? id : undefined}
          // The menu key must not bring up the browser's own menu over this one.
          onContextMenu={(event) => event.preventDefault()}
        >
          {message && (
            <p id={id} className={s.message}>
              {message}
            </p>
          )}
          <M.RadioGroup value={String(chosen)} onValueChange={choose}>
            {choices.map((choice, at) => (
              <M.RadioItem
                // By place: `null` is a value too, and the list is replaced as a whole.
                key={at}
                value={String(at)}
                textValue={choice.label}
                disabled={choice.disabled}
                className={s.item}
                aria-labelledby={`${id}:${at}`}
                aria-describedby={choice.note ? `${id}:${at}:note` : undefined}
                onKeyDown={ignoreHeld}
              >
                <span className={s.check}>
                  <M.ItemIndicator>
                    <Check size={14} aria-hidden="true" />
                  </M.ItemIndicator>
                </span>
                <span className={s.words}>
                  <span id={`${id}:${at}`}>
                    {choice.label}
                    {choice.mark && (
                      <>
                        {" "}
                        <span className={s.mark}>{choice.mark}</span>
                      </>
                    )}
                  </span>
                  {choice.note && (
                    <span id={`${id}:${at}:note`} className={s.note}>
                      {choice.note}
                    </span>
                  )}
                </span>
              </M.RadioItem>
            ))}
          </M.RadioGroup>
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}

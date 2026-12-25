import { type CompositionEvent, type KeyboardEvent, useEffect, useRef, useState } from "react";
import { usePreferences } from "../../settings/preferences";
import { composeKeys } from "./composeKey";

export interface ComposeFieldProps {
  onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>): void;
  onKeyUp(event: KeyboardEvent<HTMLTextAreaElement>): void;
  onBlur(): void;
  onCompositionStart(event: CompositionEvent<HTMLTextAreaElement>): void;
  onCompositionEnd(event: CompositionEvent<HTMLTextAreaElement>): void;
}

/**
 * `composeKeys` for a `<textarea>`. A change of `target` drops what was pressed or waiting for the old one.
 * `enterSends`: for a box in which Enter does not do what the user has set for instructions.
 */
export function useComposeKeys(
  target: string,
  send: () => void,
  enterSends = () => usePreferences.getState().enterSends,
): { field: ComposeFieldProps; submit(): void } {
  // A send that waited runs as the screen is then, not as it was at the press.
  const latest = useRef(send);
  latest.current = send;
  const [keys] = useState(() =>
    composeKeys({
      enterSends,
      send: () => latest.current(),
    }),
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: another target is what drops them.
  useEffect(() => () => keys.reset(), [keys, target]);
  return {
    field: {
      onKeyDown(event) {
        const { key, code, keyCode, repeat, ctrlKey, shiftKey, altKey, metaKey } = event;
        const { isComposing } = event.nativeEvent;
        const pressed = { key, code, keyCode, isComposing, repeat, ctrlKey, shiftKey, altKey, metaKey };
        // On React's event: a form around the box reads that one.
        if (keys.down(pressed).prevent) event.preventDefault();
      },
      onKeyUp: (event) => keys.up({ key: event.key, code: event.code }),
      onBlur: keys.blur,
      onCompositionStart: keys.compositionStart,
      onCompositionEnd: keys.compositionEnd,
    },
    submit: keys.submit,
  };
}

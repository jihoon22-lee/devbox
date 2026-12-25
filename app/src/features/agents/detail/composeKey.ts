/**
 * What Enter, Tab and Esc do wherever an instruction to an agent is written. One press does one
 * thing, and the Enter that ends a composition (Korean input) is not the one that sends.
 */
export interface PressedKey {
  key: string;
  code?: string;
  keyCode?: number;
  isComposing?: boolean;
  repeat?: boolean;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
}
export type ComposeAct = "newline" | "send" | "pick" | "close" | "none";
/** What a key that is still down has done already. `composed`: it was spent on ending a composition. */
export type Press = "newline" | "send" | "pick" | "composed";

const composingKey = (event: PressedKey) => !!event.isComposing || event.keyCode === 229;

/** While composing `key` is "Process": only `code` tells which key it is. */
function keyOf({ key, code }: PressedKey): string {
  if (key === "Enter" || code === "Enter" || code === "NumpadEnter") return "Enter";
  return key === "Tab" || code === "Tab" ? "Tab" : key;
}

export function composeKey(
  event: PressedKey,
  { enterSends, menuOpen, press }: { enterSends: boolean; menuOpen: boolean; press?: Press },
): ComposeAct {
  if (event.altKey || event.metaKey) return "none";
  const key = keyOf(event);
  const fresh = !event.repeat && (!press || press === "newline");
  if (key === "Enter") {
    // Sent once the composition is over.
    if (composingKey(event)) return event.ctrlKey && fresh ? "send" : "none";
    if (press === "send" || press === "pick") return "none";
    // Held since before it got here.
    if (event.repeat && press !== "newline") return "none";
    if (event.ctrlKey) return fresh ? "send" : "none";
    if (event.shiftKey) return "newline";
    if (event.repeat || press === "composed") return menuOpen || enterSends ? "none" : "newline";
    return menuOpen ? "pick" : enterSends ? "send" : "newline";
  }
  if (composingKey(event) || !menuOpen) return "none";
  if (key === "Tab") return !event.shiftKey && !event.ctrlKey && fresh ? "pick" : "none";
  return key === "Escape" ? "close" : "none";
}

export function keysText(enterSends: boolean, verb: string): string {
  return enterSends ? `Shift+Enter 줄바꿈, Enter ${verb}` : `Enter 줄바꿈, Ctrl+Enter ${verb}`;
}

/** The presses and the composition of one input. A `<textarea>` and an editor use it alike. */
export interface ComposeKeys {
  /** Does what the key decides, and says whether to keep the browser and the editor from acting. */
  down(event: PressedKey): { act: ComposeAct; prevent: boolean };
  up(event: PressedKey): void;
  blur(): void;
  compositionStart(): void;
  compositionEnd(): void;
  /** Of a button or a form. While composing it sends once, after the composition. */
  submit(): void;
  /** The target changed or went away: a send that was waiting is dropped too. */
  reset(): void;
}

const MODIFIER = /^(Control|Shift|Alt)/;
/** Whether a key is pressed on the way to another press, so that it keeps a waiting send. */
export const isModifier = ({ key, code }: PressedKey) => MODIFIER.test(key) || MODIFIER.test(code ?? "");

export function composeKeys(does: {
  enterSends(): boolean;
  send(): void;
  menuOpen?(): boolean;
  pick?(): void;
  close?(): void;
}): ComposeKeys {
  let composing = false;
  /** A send that waits for the composition to end, then for the task after that. */
  let waiting: "composition" | ReturnType<typeof setTimeout> | undefined;
  const presses = new Map<string, Press>();
  const drop = () => {
    clearTimeout(typeof waiting === "string" ? undefined : waiting);
    waiting = undefined;
  };
  const submit = () => {
    if (composing) {
      waiting ??= "composition";
      return;
    }
    // Its task is on the way.
    if (waiting !== undefined && waiting !== "composition") return;
    // No composition is open, so nothing would end this wait.
    waiting = undefined;
    does.send();
  };
  return {
    down(event) {
      const key = keyOf(event);
      if (key !== "Enter" && !isModifier(event)) drop();
      const now = composing ? { ...event, isComposing: true } : event;
      const busy = composingKey(now);
      const act = composeKey(now, {
        enterSends: does.enterSends(),
        menuOpen: !!does.menuOpen?.(),
        press: presses.get(key),
      });
      if (key === "Enter" && busy) {
        // A repeat keeps what the key has done already.
        if (!event.repeat || !presses.has(key)) presses.set(key, "composed");
      } else if (act === "newline" || act === "send" || act === "pick") presses.set(key, act);
      if (act === "send") {
        if (busy) waiting ??= "composition";
        else submit();
      } else if (act === "pick") does.pick?.();
      else if (act === "close") does.close?.();
      return {
        act,
        prevent:
          act === "send" ||
          act === "pick" ||
          act === "close" ||
          // A Tab still held after it picked would move the focus on.
          (act === "none" && !busy && (key === "Enter" || (key === "Tab" && presses.get(key) === "pick"))),
      };
    },
    up: (event) => void presses.delete(keyOf(event)),
    blur: () => presses.clear(),
    compositionStart: () => {
      composing = true;
    },
    compositionEnd() {
      composing = false;
      if (waiting !== "composition") return;
      // A task, not a microtask: an editor puts the last letter in during a microtask after this event.
      waiting = setTimeout(() => {
        waiting = undefined;
        does.send();
      }, 0);
    },
    submit,
    reset() {
      composing = false;
      drop();
      presses.clear();
    },
  };
}

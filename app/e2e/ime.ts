/** Imitates the Korean input method through DevTools: one key types one jamo. Chromium only. */
import type { CDPSession, Page } from "@playwright/test";
import { hangulSteps, type Step } from "./hangul";

interface Key {
  code: string;
  key: string;
  windowsVirtualKeyCode: number;
  text?: string;
  modifiers?: number;
}

const SHIFT = 8;
const CTRL = 2;
/** The key code a key press has while the input method holds it. */
const PROCESS = 229;
const ENTER: Key = { code: "Enter", key: "Enter", windowsVirtualKeyCode: 13 };
const BACKSPACE: Key = { code: "Backspace", key: "Backspace", windowsVirtualKeyCode: 8 };
const letter = ({ code, shift }: Step): Key => ({
  code,
  key: shift ? code.slice(3) : code.slice(3).toLowerCase(),
  windowsVirtualKeyCode: code.charCodeAt(3),
  ...(shift && { modifiers: SHIFT }),
});

export class Ime {
  /** The text being composed, "" when nothing is. */
  private composing = "";
  constructor(
    private readonly page: Page,
    private readonly cdp: CDPSession,
  ) {}

  /** Types a text jamo by jamo. With `finish` false the last syllable stays composed. */
  async type(
    text: string,
    { finish = true, onStep }: { finish?: boolean; onStep?(n: number): Promise<void> } = {},
  ): Promise<void> {
    for (const [index, step] of hangulSteps(text).entries()) {
      if (step.plain) {
        await this.commit();
        await this.page.keyboard.type(step.plain);
        await this.frame();
      } else {
        // The next syllable's composition follows the commit at once, with no frame between them.
        await this.held(letter(step), () =>
          Promise.all([step.commit && this.insert(step.commit), this.set(step.preview)]),
        );
      }
      await onStep?.(index + 1);
    }
    if (finish) await this.commit();
  }

  /** Replaces the composed text without a key. */
  async compose(text: string): Promise<void> {
    await this.set(text);
    await this.frame();
  }

  async commit(): Promise<void> {
    if (!this.composing) return;
    await this.insert(this.composing);
    await this.frame();
  }

  /** Backspace while composing: each text in turn. An empty one cancels the composition. */
  async shrink(previews: readonly string[]): Promise<void> {
    for (const preview of previews) await this.held(BACKSPACE, () => this.set(preview));
  }

  /** The three orders in which an Enter that ends a composition reaches the page. */
  async enter(order: "swallowed" | "passes" | "after", { ctrl = false } = {}): Promise<void> {
    if (!this.composing) throw new Error("Nothing is being composed");
    const held = ctrl ? { modifiers: CTRL } : {};
    if (order === "after") await this.commit();
    else {
      await this.down({ ...ENTER, ...held, key: "Process", windowsVirtualKeyCode: PROCESS });
      await this.insert(this.composing);
    }
    // With Ctrl held the key types nothing.
    if (order !== "swallowed") await this.down({ ...ENTER, ...(ctrl ? held : { text: "\r" }) });
    await this.up({ ...ENTER, ...held });
    await this.frame();
  }

  /** An arrow while composing: the input method ends the composition and lets the key pass, as with an Enter that `passes`. */
  async arrow(key: "ArrowUp" | "ArrowDown"): Promise<void> {
    if (!this.composing) throw new Error("Nothing is being composed");
    const arrow = { code: key, key, windowsVirtualKeyCode: key === "ArrowUp" ? 38 : 40 };
    await this.down({ ...arrow, key: "Process", windowsVirtualKeyCode: PROCESS });
    await this.insert(this.composing);
    await this.down(arrow);
    await this.up(arrow);
    await this.frame();
  }

  /** A key the input method takes: what the page is told happens between its press and release. */
  private async held(key: Key, between: () => Promise<unknown>) {
    await this.down({ ...key, key: "Process", windowsVirtualKeyCode: PROCESS });
    await between();
    await this.up(key);
    await this.frame();
  }

  private down(key: Key) {
    return this.cdp.send("Input.dispatchKeyEvent", { type: key.text ? "keyDown" : "rawKeyDown", ...key });
  }

  private up(key: Key) {
    return this.cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
  }

  private set(text: string) {
    this.composing = text;
    return this.cdp.send("Input.imeSetComposition", {
      text,
      selectionStart: text.length,
      selectionEnd: text.length,
    });
  }

  private insert(text: string) {
    this.composing = "";
    return this.cdp.send("Input.insertText", { text });
  }

  private frame() {
    return this.page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));
  }
}

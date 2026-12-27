/** What the measuring of the candidates over the composer needs. */
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { WAIT_MS } from "./measure";

/**
 * Listens for the next press of `key`: `window.chatTyped` is the time from it to the first screen update after a list
 * whose first candidate starts with `first` stands at its place. Before that the list is laid out far above the
 * screen, and one that is dimmed still shows what was found for the letter before.
 */
export const listenForList = (page: Page, key: string, first: string) =>
  page.evaluate(
    ({ key, first, wait }) => {
      let pressed = 0;
      const press = (event: KeyboardEvent) => {
        if (event.key === key) pressed ||= event.timeStamp;
      };
      addEventListener("keydown", press, true);
      window.chatTyped = window
        .seen(() => {
          if (!pressed) return;
          const list = document.querySelector(".cm-tooltip:not(.cm-tooltip-autocomplete-disabled)");
          const root = list?.querySelector('[role="option"]');
          if (!list || list.getBoundingClientRect().top <= 0 || !root?.textContent?.startsWith(first)) return;
          return { root, text: first, offset: 0 };
        }, wait)
        .then((at) => {
          removeEventListener("keydown", press, true);
          return at === null ? null : at - pressed;
        });
    },
    { key, first, wait: WAIT_MS },
  );

/** 20,000 files, as many as the daemon lists. One in 200 is a `quick-…`, the only names with a `q`. */
export function fillFolder(folder: string) {
  for (let part = 0; part < 20; part++) {
    const inner = join(folder, `part-${part}`);
    mkdirSync(inner, { recursive: true });
    for (let n = 0; n < 1000; n++) writeFileSync(join(inner, `${n % 200 ? "file" : "quick"}-${n}.ts`), "");
  }
}

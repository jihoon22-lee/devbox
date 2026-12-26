/** A test with the editor alone: no daemon and no gateway, only Vite and the page in `pages/note-editor.tsx`. */
import { randomBytes } from "node:crypto";
import { resolve } from "node:path";
import { test as base, expect, type Page } from "@playwright/test";
import { createServer } from "vite";
import { Ime } from "./ime";
import type { NoteEditorPage } from "./pages/note-editor";
import { endpoints, ViteCache } from "./workers";

type Editor = Window & { noteEditor: NoteEditorPage };

export interface EditorPage {
  page: Page;
  ime: Ime;
  /**
   * Opens one note. `layer` is a name the page knows, by default what notes use; `zoom` is `<html>`'s;
   * `views` adds the buttons of the three views.
   */
  open(text: string, options?: Parameters<NoteEditorPage["open"]>[1]): Promise<void>;
  /** The editor's text, the text on screen, the saved text, the compositions and the calls of `onLayerFailed`. */
  read(): Promise<{ text: string; shown: string; saved: string; starts: number; ends: number; failed: number }>;
  /** The file on disk changed to this. */
  outside(text: string): Promise<void>;
  /** The text after undoing everything. */
  undoAll(): Promise<string>;
}

export type Methods = Omit<NoteEditorPage, "open">;
/** The page's own functions that `EditorPage` does not have. */
export function call<M extends keyof Methods>(
  { page }: EditorPage,
  name: M,
  ...args: Parameters<Methods[M]>
): Promise<Awaited<ReturnType<Methods[M]>>> {
  return page.evaluate(
    ([name, args]) =>
      (window as unknown as { noteEditor: Record<string, (...args: unknown[]) => unknown> }).noteEditor[name]?.(
        ...args,
      ),
    [name, args] as [string, unknown[]],
  ) as Promise<Awaited<ReturnType<Methods[M]>>>;
}

export const test = base.extend<{ editor: EditorPage }, { site: string }>({
  site: [
    async ({ browser }, use, worker) => {
      const { host, port, origin } = endpoints(worker.parallelIndex);
      const cache = new ViteCache();
      // The config throws without these two.
      process.env.DEVBOX_E2E_VITE_CACHE = cache.ownedPath();
      process.env.VITE_DEVBOX_INSTANCE = `test-${randomBytes(6).toString("hex")}`;
      try {
        const server = await createServer({
          configFile: resolve("e2e/vite.config.ts"),
          server: { host, port, strictPort: true },
        });
        try {
          await server.listen();
          // Vite prebundles on the first visit, which would else come out of the first test's time.
          const first = await browser.newPage();
          await first.goto(`${origin}/e2e/pages/note-editor.html`);
          await first.waitForFunction(() => "noteEditor" in window);
          await first.close();
          await use(origin);
        } finally {
          await server.close();
        }
      } finally {
        cache.close();
      }
    },
    { scope: "worker", timeout: 120_000 },
  ],
  editor: async ({ page, site }, use) => {
    const outside: string[] = [];
    const uncaught: string[] = [];
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (url.protocol !== "data:" && url.hostname !== "127.0.0.1") outside.push(url.origin);
    });
    page.on("pageerror", (error) => uncaught.push(error.message));
    await page.goto(`${site}/e2e/pages/note-editor.html`);
    await page.waitForFunction(() => "noteEditor" in window);
    const ime = new Ime(page, await page.context().newCDPSession(page));
    await use({
      page,
      ime,
      open: (text, options) =>
        page.evaluate(([text, options]) => (window as unknown as Editor).noteEditor.open(text, options), [
          text,
          options,
        ] as const),
      read: () => page.evaluate(() => (window as unknown as Editor).noteEditor.read()),
      outside: (text) => page.evaluate((text) => (window as unknown as Editor).noteEditor.outside(text), text),
      undoAll: () => page.evaluate(() => (window as unknown as Editor).noteEditor.undoAll()),
    });
    expect(outside).toEqual([]);
    expect(uncaught).toEqual([]);
  },
});
export { expect };

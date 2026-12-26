import type { EditorView } from "@codemirror/view";
import type { Page } from "@playwright/test";

export type View = "편집" | "원문" | "읽기";
export interface Look {
  /** The editor of the note on the screen, also while it is hidden behind what is read. */
  view(): EditorView;
  /** Where the letters of `text`, which stands once in the note, are on the screen. */
  topOf(text: string, region?: string): number;
  /** Presses the button of a view and waits until it is painted. Many times faster than from outside. */
  choose(name: View): Promise<void>;
  /** What `read` finds in the next frame, right before it is painted: with nothing the page still has to correct. */
  painted<T>(read: () => T): Promise<T>;
  /** Where the letters of `text` are in every frame from now on. */
  watch(text: string): number[];
}
declare const look: Look;

export const frames = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

export async function installLook(page: Page) {
  await page.evaluate(async (path) => {
    const { activeEditors } = (await import(/* @vite-ignore */ path)) as { activeEditors: Map<string, EditorView> };
    // New sizes are told right before a frame is painted, those of elements further in last.
    const outer = document.body.appendChild(document.createElement("div"));
    const inner = outer.appendChild(document.createElement("div"));
    outer.style.cssText = "position: fixed; visibility: hidden; width: 1px";
    const flip = ({ style }: HTMLElement) => {
      style.height = style.height === "1px" ? "2px" : "1px";
    };
    let readers: (() => void)[] = [];
    const sizes = new ResizeObserver((entries) => {
      if (entries.every(({ target }) => target !== inner)) return flip(inner);
      const now = readers;
      readers = [];
      for (const read of now) read();
    });
    sizes.observe(outer);
    sizes.observe(inner);
    const look: Look = {
      view() {
        const view = [...activeEditors.values()].find(({ dom }) => dom.closest("article")?.getClientRects().length);
        if (!view) throw new Error("No note on the screen");
        return view;
      },
      topOf(text, region) {
        const view = look.view();
        if (view.scrollDOM.clientHeight && !region) {
          const at = view.state.doc.toString().indexOf(text);
          return view.coordsAtPos(at)?.top ?? view.lineBlockAt(at).top + view.documentTop;
        }
        const page = document.querySelector(`[aria-label="${region ?? "읽기"}"] [data-preview=""]`);
        const texts = document.createTreeWalker(page as Element, NodeFilter.SHOW_TEXT);
        while (texts.nextNode()) {
          const node = texts.currentNode as Text;
          const at = node.data.indexOf(text);
          if (at < 0) continue;
          const range = document.createRange();
          range.setStart(node, at);
          range.setEnd(node, at + 1);
          return (range.getClientRects()[0] as DOMRect).top;
        }
        throw new Error(`Not on the screen: ${text}`);
      },
      async choose(name) {
        const buttons = [...document.querySelectorAll<HTMLElement>('[aria-label="노트 보기"] button')];
        buttons.find(({ textContent }) => textContent === name)?.click();
        const frame = () => new Promise((done) => requestAnimationFrame(done));
        const read = () => !!document.querySelector('[aria-label="읽기"]');
        do await frame();
        while (read() !== (name === "읽기"));
        await frame();
      },
      painted(read) {
        return new Promise((done) =>
          requestAnimationFrame(() => {
            // Once for all that wait: twice would be no change.
            if (readers.push(() => done(read())) === 1) flip(outer);
          }),
        );
      },
      watch(text) {
        const tops: number[] = [];
        const next = async () => {
          tops.push(await look.painted(() => look.topOf(text)));
          void next();
        };
        void next();
        return tops;
      },
    };
    Object.assign(window, { look });
  }, "/src/features/documents/editorStates.ts");
}

export const topOf = (page: Page, text: string, region?: string) =>
  page.evaluate(([text, region]) => look.painted(() => look.topOf(text, region)), [text, region] as const);
/** What the editor holds. */
export const held = (page: Page) =>
  page.evaluate(() => {
    const { doc, selection } = look.view().state;
    return { text: doc.toString(), anchor: selection.main.anchor, head: selection.main.head };
  });

/** Brings `text` to `y` pixels below the top of the editor. The cursor goes there too, or to the start of the note. */
export async function goTo(page: Page, text: string, y: number, cursor: boolean) {
  await page.evaluate(
    ([text, y, cursor]) => {
      const view = look.view();
      const at = view.state.doc.toString().indexOf(text);
      view.dispatch({
        selection: { anchor: cursor ? at : 0 },
        effects: (view.constructor as typeof EditorView).scrollIntoView(at, { y: "start", yMargin: y }),
      });
    },
    [text, y, cursor] as const,
  );
  await frames(page);
}

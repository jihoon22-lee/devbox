/** The three views of a note, with the real daemon: a change of view moves nothing and writes nothing. */
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import type { EditorView } from "@codemirror/view";
import type { Page } from "@playwright/test";
import { bigNote } from "./big-note";
import { Ime } from "./ime";
import { expect, test } from "./support";

type View = "편집" | "원문" | "읽기";
interface Look {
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

const button = (page: Page, view: View) =>
  page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: view, exact: true });
const reading = (page: Page) => page.getByRole("region", { name: "읽기" });
const editor = (page: Page) => page.getByRole("textbox", { name: "노트 편집기" });
const frames = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

/** Presses the button and waits until the view is on the screen. */
async function choose(page: Page, view: View) {
  await button(page, view).click();
  await expect(button(page, view)).toHaveAttribute("aria-pressed", "true");
  await expect(view === "읽기" ? reading(page) : editor(page)).toBeVisible({ timeout: 15_000 });
  await frames(page);
}

/** The same for several views in turn, from inside the page. */
const change = (page: Page, ...views: View[]) =>
  page.evaluate(async (views) => {
    for (const view of views) await look.choose(view);
  }, views);

function write(stack: { home: string }, path: string, text: string | Buffer) {
  const file = join(stack.home, "notes", path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
  return file;
}

async function open(page: Page, stack: { gatewayUrl: string }, path: string) {
  await page.setViewportSize({ width: 760, height: 640 });
  await page.goto(
    `/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&path=${encodeURIComponent(path)}`,
  );
  await expect(editor(page)).toHaveAttribute("aria-readonly", "false", { timeout: 15_000 });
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

/** Brings the tab of a note to the front, a new one when it has none. */
async function go(page: Page, path: string, place?: "preview") {
  await page.evaluate(
    async ([open, path, place]) => {
      const { openTarget } = (await import(/* @vite-ignore */ open)) as typeof import("../src/workbench/open");
      openTarget({ kind: "document", root: "vault", path }, { place });
    },
    ["/src/workbench/open.ts", path, place] as const,
  );
  await expect(page.locator(`[data-pane-target*=${JSON.stringify(path)}]`).getByRole("article")).toBeVisible();
}

const topOf = (page: Page, text: string, region?: string) =>
  page.evaluate(([text, region]) => look.painted(() => look.topOf(text, region)), [text, region] as const);
/** What the editor holds. */
const held = (page: Page) =>
  page.evaluate(() => {
    const { doc, selection } = look.view().state;
    return { text: doc.toString(), anchor: selection.main.anchor, head: selection.main.head };
  });

/** Brings `text` to `y` pixels below the top of the editor. The cursor goes there too, or to the start of the note. */
async function goTo(page: Page, text: string, y: number, cursor: boolean) {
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
/** Scrolls what is read as a wheel does, until `text` is at the top. Its diagrams are drawn by then. */
async function readFrom(page: Page, text: string) {
  await expect(reading(page).locator(".mermaid-block:empty")).toHaveCount(0, { timeout: 15_000 });
  const drawn = await reading(page)
    .locator(".mermaid-block")
    .evaluateAll((blocks) =>
      blocks.map((block) => block.querySelector("svg :is(.node, .actor)")?.getBoundingClientRect().height ?? 0),
    );
  expect(Math.min(...drawn), "the smallest diagram").toBeGreaterThan(5);
  await reading(page).evaluate((page, text) => {
    page.dispatchEvent(new WheelEvent("wheel"));
    page.scrollTop += look.topOf(text) - page.getBoundingClientRect().top;
  }, text);
  await frames(page);
}

const NOTE = bigNote(32 * 1024);
const SECTIONS = [...NOTE.matchAll(/^## 절 (\d+)$/gm)].map((match) => Number(match[1]));

test("the line at the cursor stays where it is through every view, and so do the selection and the undo", async ({
  page,
  stack,
}) => {
  test.slow();
  write(stack, "큰 노트.md", NOTE);
  await open(page, stack, "큰 노트.md");
  const line = `절 ${SECTIONS[Math.floor(SECTIONS.length / 2)]}의 문단이다`;
  await goTo(page, line, 200, true);
  await editor(page).focus();
  await page.keyboard.type("앞");
  await page.keyboard.press("Shift+ArrowRight");
  const before = await held(page);
  expect(before.text).toBe(NOTE.replace(line, `앞${line}`));
  expect(before.head).toBe(before.anchor + 1);

  const first = await topOf(page, line);
  const painted = await page.evaluateHandle((line) => look.watch(line), line);
  let last = first;
  for (let round = 0; round < 5; round++)
    for (const view of ["원문", "읽기", "편집"] as const) {
      await choose(page, view);
      const now = await topOf(page, line);
      expect(Math.abs(now - last), `${view}, round ${round}`).toBeLessThanOrEqual(3);
      last = now;
    }
  expect(Math.abs(last - first)).toBeLessThanOrEqual(1.5);
  const tops = await painted.jsonValue();
  expect(tops.length).toBeGreaterThan(30);
  // No frame shows it elsewhere, also while the diagrams above it are drawn.
  expect(tops.filter((top) => Math.abs(top - first) > 3)).toEqual([]);

  expect(await held(page)).toEqual(before);
  await expect(editor(page)).toBeFocused();
  await page.keyboard.press("Control+z");
  expect((await held(page)).text).toBe(NOTE);
  await page.keyboard.press("Control+z");
  expect((await held(page)).text).toBe(NOTE);
});

test("eighteen places scrolled to in the editor and in the reading view are there again on the way back", async ({
  page,
  stack,
}) => {
  test.slow();
  write(stack, "큰 노트.md", NOTE);
  await open(page, stack, "큰 노트.md");
  const places = SECTIONS.slice(1, 10).flatMap((n) => [`절 ${n}`, `절 ${n}의 문단이다`]);
  expect(places).toHaveLength(18);
  const moved: Record<string, number> = {};
  /** In the note `절 1` also begins `절 10`; the line end is not in what is read. */
  const inSource = (place: string) => (/\d$/.test(place) ? `${place}\n` : place);
  for (const place of places) {
    await goTo(page, inSource(place), 0, false);
    const first = await topOf(page, inSource(place));
    await change(page, "원문", "읽기", "편집");
    moved[`the editor at ${place}`] = (await topOf(page, inSource(place))) - first;
  }
  await choose(page, "읽기");
  for (const place of places) {
    await readFrom(page, place);
    const first = await topOf(page, place);
    await change(page, "편집", "읽기");
    moved[`the reading view at ${place}`] = (await topOf(page, place)) - first;
  }
  expect(Object.entries(moved).filter(([, by]) => Math.abs(by) > 1.5)).toEqual([]);
});

test("[읽기] in the middle of a word shows the word", async ({ page, stack }) => {
  write(stack, "낱말.md", "# 제목\n\n둘째 \n");
  await open(page, stack, "낱말.md");
  await editor(page).focus();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("ArrowLeft");
  const ime = new Ime(page, await page.context().newCDPSession(page));
  await ime.type("하나", { finish: false });
  await choose(page, "읽기");
  await expect(reading(page)).toContainText("둘째 하나");
  expect((await held(page)).text).toBe("# 제목\n\n둘째 하나\n");
});

test("one line break is a new line in every view and in the split", async ({ page, stack }) => {
  write(stack, "두 줄.md", "첫 줄\n둘째 줄\n");
  await open(page, stack, "두 줄.md");
  const apart = async (region?: string) =>
    (await topOf(page, "둘째 줄", region)) - (await topOf(page, "첫 줄", region));
  await page.getByRole("button", { name: "미리보기 분할" }).click();
  await expect(page.getByRole("region", { name: "미리보기" })).toContainText("둘째 줄");
  expect(await apart("미리보기")).toBeGreaterThan(10);
  for (const view of ["편집", "원문", "읽기"] as const) {
    await choose(page, view);
    expect(await apart(), view).toBeGreaterThan(10);
  }
});

test("a paragraph pressed three times in [읽기] is what a new task gets, as it is written", async ({ page, stack }) => {
  test.slow();
  write(stack, "고르기.md", "# 제목\n\n첫 **문단**이다.\n\n- 하나\n- 둘\n");
  await open(page, stack, "고르기.md");
  await choose(page, "읽기");
  // The press on the button must not take the selection away.
  await reading(page).getByText("이다.").click({ clickCount: 3 });
  const create = page.getByRole("button", { name: "에이전트 작업 만들기" });
  await create.click();
  const instruction = page.getByRole("dialog").getByLabel("지시문");
  await expect(instruction).toHaveValue("첫 **문단**이다.");
  await page.getByRole("dialog").getByRole("button", { name: "닫기" }).last().click();
  // A letter in a list is the whole list. The middle of the item is behind the letter.
  await reading(page)
    .getByText("둘", { exact: true })
    .dblclick({ position: { x: 5, y: 8 } });
  await create.click();
  await expect(instruction).toHaveValue("- 하나\n- 둘");
  await expect(page.getByText(/고른 글이/)).toHaveCount(0);
});

test("a new task from a long note says where its text ends and goes there", async ({ page, stack }) => {
  test.slow();
  write(stack, "긴 글.md", `${"가".repeat(33)}\n`.repeat(1000));
  await open(page, stack, "긴 글.md");
  await page.getByRole("button", { name: "에이전트 작업 만들기" }).click();
  const said = "‘긴 글’을 처음부터 넣었습니다. 지시문은 64 KiB까지라 1,001줄 가운데 656번째 줄에서 끝납니다.";
  await expect(page.getByText(`고른 글이 없어 ${said}`)).toBeVisible();
  const instruction = page.getByRole("dialog").getByLabel("지시문");
  const below = () =>
    instruction.evaluate((area: HTMLTextAreaElement) => area.scrollHeight - area.clientHeight - area.scrollTop);
  await instruction.evaluate((area) => area.scrollTo(0, 0));
  expect(await below()).toBeGreaterThan(1000);
  await page.getByRole("button", { name: "끝난 곳 보기" }).click();
  await expect(instruction).toBeFocused();
  await expect(instruction).toBeInViewport();
  expect(await below()).toBeLessThan(2);
  await page.keyboard.type("끝");
  expect(await instruction.inputValue()).toMatch(/가끝$/);
});

test("a word still being composed stays whole when a link is added and when a new task is made", async ({
  page,
  stack,
}) => {
  test.slow();
  await stack.gammaProjectId();
  const file = write(stack, "낱말.md", "둘째 \n");
  await open(page, stack, "낱말.md");
  const ime = new Ime(page, await page.context().newCDPSession(page));
  const cursor = async () => {
    await editor(page).focus();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("ArrowLeft");
  };
  await cursor();
  await ime.type("하나", { finish: false });
  await page.getByRole("button", { name: "관련 작업 연결" }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: /^gamma/ })
    .click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const text = async () => (await held(page)).text.replace(/\[gamma\]\(devbox:project\/[^)]+\)/, "<gamma>");
  expect(await text()).toBe("둘째 하나<gamma>\n");
  await cursor();
  await ime.type("셋", { finish: false });
  await page.getByRole("button", { name: "에이전트 작업 만들기" }).click();
  expect(await text()).toBe("둘째 하나<gamma>셋\n");
  const instruction = page.getByRole("dialog").getByLabel("지시문");
  await expect(instruction).toHaveValue((await held(page)).text);
  await expect.poll(() => readFileSync(file, "utf8")).toBe((await held(page)).text);
});

test("looking at a note in every view leaves its file as it is", async ({ page, stack }) => {
  test.slow();
  const awkward = resolve("../crates/notes/tests/fixtures/awkward");
  const notes = new Map<string, string | Buffer>(
    readdirSync(awkward)
      .filter((name) => name.endsWith(".md"))
      .map((name) => [name, readFileSync(join(awkward, name))]),
  );
  expect(notes.size).toBe(17);
  notes.set("빈 줄.md", "\n\n\n");
  notes.set("앞부분.md", "---\ntags: [하나]\n---");
  const print = (file: string) => ({
    hash: createHash("sha256").update(readFileSync(file)).digest("hex"),
    mtime: statSync(file, { bigint: true }).mtimeNs,
  });
  const files = [...notes].map(([path, text]) => write(stack, path, text));
  const before = files.map(print);
  await open(page, stack, "empty.md");
  for (const path of notes.keys()) {
    await go(page, path, "preview");
    await choose(page, "편집");
    await expect(editor(page)).toHaveAttribute("aria-readonly", "false", { timeout: 15_000 });
    await change(page, "원문", "읽기", "편집");
  }
  // A change would be saved a second after it.
  await page.waitForTimeout(1500);
  expect(files.map(print)).toEqual(before);
});

test("a pressed box changes one letter of the file, with its byte order mark and line ends", async ({
  page,
  stack,
}) => {
  const text = "\uFEFF# 할 일\r\n\r\n- [ ] 하나\r\n- [x] 둘\r\n\r\n끝";
  const file = write(stack, "할 일.md", text);
  await open(page, stack, "할 일.md");
  await choose(page, "읽기");
  await reading(page).getByRole("checkbox", { name: "하나" }).click();
  await expect(reading(page).getByRole("checkbox", { name: "하나" })).toBeChecked();
  await expect.poll(() => readFileSync(file, "utf8"), { timeout: 10_000 }).toBe(text.replace("[ ] 하나", "[x] 하나"));
});

test("a note is where it was after another tab, in the editor and in the reading view", async ({ page, stack }) => {
  test.slow();
  write(stack, "큰 노트.md", NOTE);
  write(stack, "다른 노트.md", "다른 글\n");
  await open(page, stack, "큰 노트.md");
  const place = `절 ${SECTIONS[4]}의 문단이다`;
  await goTo(page, place, 0, false);
  const edited = await topOf(page, place);
  await go(page, "다른 노트.md");
  await choose(page, "읽기");
  await go(page, "큰 노트.md");
  await expect(editor(page)).toBeVisible();
  await frames(page);
  expect(Math.abs((await topOf(page, place)) - edited)).toBeLessThanOrEqual(1.5);

  await choose(page, "읽기");
  await readFrom(page, place);
  const read = await topOf(page, place);
  await go(page, "다른 노트.md");
  await expect(reading(page)).toContainText("다른 글");
  await go(page, "큰 노트.md");
  await expect(reading(page)).toContainText(place);
  await frames(page);
  expect(Math.abs((await topOf(page, place)) - read)).toBeLessThanOrEqual(1.5);
  await choose(page, "편집");
  expect(Math.abs((await topOf(page, place)) - read)).toBeLessThanOrEqual(3);
});

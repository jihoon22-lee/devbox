/** The three views of a note, with the real daemon: a change of view moves nothing and writes nothing. */
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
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
  await installLook(page);
}

async function installLook(page: Page) {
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
  const definition = readFileSync(resolve("../crates/notes/tests/fixtures/default-definition.txt"), "utf8");
  const before = "# 제목\n\n~~~devbox-db\n" + definition + "~~~\n\n둘째 ";
  write(stack, "낱말.md", before + "\n");
  await open(page, stack, "낱말.md");
  await editor(page).focus();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("ArrowLeft");
  const ime = new Ime(page, await page.context().newCDPSession(page));
  await ime.type("하나", { finish: false });
  await choose(page, "읽기");
  await expect(reading(page)).toContainText("둘째 하나");
  await expect(reading(page)).toContainText("행이 없습니다.");
  expect((await held(page)).text).toBe(before + "하나\n");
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

/** Visit each replacement, including the ones at the start of the file with no preceding line. */
async function arrows(page: Page, path: string) {
  const content = editor(page);
  const tables = content.locator(".cm-note-grid table");
  if (path === "tables.md") await expect(tables.first()).toBeVisible();
  for (const table of await tables.all()) {
    const cells = table.getByRole("textbox");
    await cells.first().focus();
    await page.keyboard.press("Shift+F10");
    const menu = page.getByRole("menu", { name: "표 메뉴" });
    await expect(menu).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeHidden();
    for (const cell of await cells.all()) {
      await expect(cell).toBeFocused();
      await page.keyboard.press("End");
      await page.keyboard.press("ArrowRight");
    }
    await page.keyboard.press("Escape");
  }
  const positions = await page.evaluate(() => {
    const view = look.view();
    const blocks = view.contentDOM.querySelectorAll(
      ".cm-note-picture,.cm-note-diagram,.cm-note-database,.cm-note-properties",
    );
    return Array.from(blocks, (block) => view.posAtDOM(block));
  });
  for (const at of positions) {
    await page.evaluate((at) => {
      const view = look.view();
      view.focus();
      view.dispatch({ selection: { anchor: Math.max(at - 1, 0) }, scrollIntoView: true });
    }, at);
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowDown");
  }
}

/** Prefer a complete block outside properties, unclosed fences and generated summaries. */
async function menus(page: Page, path: string) {
  const samples: Record<string, string> = {
    "bom-no-newline.md": "마지막 줄바꿈",
    "callouts.md": "접는 안내",
    "crlf.md": "첫 줄",
    "database.md": "항목",
    "fence-open.md": "문단",
    "fences.md": "문단",
    "front-open.md": "본문",
    "front.md": "다음 문단",
    "html.md": "2026-12-01",
    "images.md": "원격2",
    "links.md": "그리고",
    "lists.md": "아홉",
    "mixed-eol.md": "첫 줄",
    "mixed.md": "한글 문단",
    "rules.md": "둘째 밑줄 제목",
    "tables.md": "목록 안",
  };
  const text = samples[path];
  if (path === "앞부분.md") return;
  const line = editor(page).locator(".cm-line", { hasText: text }).first();
  if (text) {
    await line.hover();
    await page.getByTitle("누르면 블록 메뉴, 끌면 옮기기").click();
    const menu = page.getByRole("menu", { name: "블록 메뉴" });
    await expect(menu).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu).toBeHidden();
  }
  await line.hover();
  await page.getByTitle("블록 넣기").click();
  const list = page.getByRole("listbox", { name: "넣을 블록" });
  await expect(list).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(list).toBeHidden();
}

test("looking changes nothing", async ({ page, stack }) => {
  test.slow();
  const external: string[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol !== "data:" && url.hostname !== "127.0.0.1") external.push(url.origin);
  });
  const awkward = resolve("../crates/notes/tests/fixtures/awkward");
  const notes = new Map<string, string | Buffer>(
    readdirSync(awkward)
      .filter((name) => name.endsWith(".md"))
      .map((name) => [name, readFileSync(join(awkward, name))]),
  );
  expect(notes.size).toBe(17);
  notes.set("빈 줄.md", "\n\n\n");
  notes.set("앞부분.md", "---\ntags: [하나]\n---");
  const template = readFileSync(resolve("../crates/notes/tests/fixtures/default-definition.txt"), "utf8");
  const definition = "점검 목록.md";
  notes.set(definition, "~~~devbox-db\n" + template.replace('"ops"', '"quiet"') + "~~~\n");
  const title = (index: number) => "검토 " + String(index).padStart(2, "0");
  const rows = Array.from({ length: 48 }, (_, index) =>
    write(
      stack,
      title(index) + ".md",
      `---\ntitle: ${title(index)}\ndevbox-row: quiet/r${index}\nstatus: doing\n---\n본문\n`,
    ),
  );
  const print = (file: string) => ({
    hash: createHash("sha256").update(readFileSync(file)).digest("hex"),
    mtime: statSync(file, { bigint: true }).mtimeNs,
  });
  const files = [...notes].map(([path, text]) => write(stack, path, text));
  files.push(...rows);
  const before = files.map(print);
  const data = join(stack.home, "data", "devbox", stack.instance);
  const journals = join(data, "journals");
  expect(existsSync(join(data, "devbox.db"))).toBe(true);
  await open(page, stack, "empty.md");
  await page.setViewportSize({ width: 1280, height: 900 });
  for (const path of notes.keys()) {
    await go(page, path, "preview");
    await expect(editor(page)).toHaveAttribute("aria-readonly", "false", { timeout: 15_000 });
    await expect(button(page, "편집")).toHaveAttribute("aria-pressed", "true");
    const lines = editor(page).locator(".cm-line:has(.cm-note-fold)");
    if (path === "mixed.md" || path === "callouts.md") await expect(lines.first()).toBeAttached();
    for (const line of await lines.all()) {
      const control = line.locator(".cm-note-fold");
      const expanded = await control.getAttribute("aria-expanded");
      await line.hover();
      await control.click();
      await expect(control).toHaveAttribute("aria-expanded", String(expanded !== "true"));
      await line.hover();
      await control.click();
      await expect(control).toHaveAttribute("aria-expanded", String(expanded === "true"));
    }
    await arrows(page, path);
    await menus(page, path);
    const outline = page.getByRole("navigation", { name: "목차" });
    await expect(outline.getByRole("heading")).toHaveText(/^목차 \d+$/);
    const last = outline.getByRole("button").last();
    if (await last.count()) await last.click();
    await page.getByRole("button", { name: "넓게 보기" }).click();
    await editor(page).evaluate((el) => {
      const pane = el.closest("article")!;
      pane.style.width = "480px";
      if (pane.clientWidth !== 480) throw new Error("Unexpected pane width");
    });
    await change(page, "원문");
    await page.evaluate(() => {
      const { scrollDOM } = look.view();
      scrollDOM.scrollTop = scrollDOM.scrollHeight;
    });
    await change(page, "읽기");
    await reading(page).evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await change(page, "편집");
    await expect(page.getByRole("status", { name: "저장 상태" })).toHaveAttribute("data-state", "Clean");
    expect(existsSync(journals) ? readdirSync(journals) : [], path).toEqual([]);
    // Keep the tab before reloading. The workbench omits previews from its saved layout.
    await go(page, path);
    await page.reload();
    await expect(
      page.locator(`[data-pane-target*="${path}"]`).getByRole("textbox", { name: "노트 편집기" }),
    ).toHaveAttribute("aria-readonly", "false", { timeout: 15_000 });
    await installLook(page);
  }
  const db = page.locator('[data-pane-target*="점검 목록.md"]');
  const grid = db.getByRole("grid");
  await expect(grid).toBeVisible();
  await grid.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  await expect(grid.getByRole("button", { name: title(47) })).toBeInViewport();
  const cancel = async (name: string, close = "취소") => {
    await db.getByRole("button", { name, exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: close, exact: true }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  };
  await cancel("새 행");
  await cancel("기존 노트 추가…");
  await cancel("속성…", "닫기");
  await db.getByRole("button", { name: "전체 메뉴" }).click();
  await page.getByRole("menuitem", { name: "보기 설정…" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "취소" }).click();
  await db.getByRole("tab", { name: "상태별", exact: true }).click();
  const board = db.getByRole("region", { name: "데이터베이스의 보드" });
  await board.getByRole("button", { name: title(0), exact: true }).hover();
  await page.mouse.down();
  await page.mouse.move(2, 2, { steps: 5 });
  await page.mouse.up();
  await expect(board.getByRole("group", { name: "진행 중 48" })).toBeVisible();
  await db.getByRole("tab", { name: "전체", exact: true }).click();
  await go(page, title(0) + ".md", "preview");
  const panel = page.getByRole("region", { name: "행 속성" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "행 속성", exact: true }).click();
  await panel.getByRole("button", { name: /행 속성/ }).click();
  await change(page, "원문", "읽기", "편집");
  // A change would be saved a second after it.
  await page.waitForTimeout(1500);
  expect(files.map(print)).toEqual(before);
  expect(existsSync(journals) ? readdirSync(journals) : []).toEqual([]);
  expect(external).toEqual([]);
});

test("the size limit", async ({ page, stack }) => {
  const limit = 2 * 1024 * 1024;
  const text = "word ".repeat(200) + "\n\n";
  const body = text.repeat(Math.ceil(limit / text.length)).slice(0, limit - 64);
  const file = write(stack, "limit.md", body);
  write(stack, "over.md", body + "x".repeat(65));
  await open(page, stack, "limit.md");
  await expect(button(page, "편집")).toHaveAttribute("aria-pressed", "true");
  const status = page.getByRole("status", { name: "저장 상태" });
  await editor(page).focus();
  await page.keyboard.type("0123456789");
  const ten = "0123456789" + body;
  await expect(status).toContainText("저장됨", { timeout: 10_000 });
  expect(readFileSync(file, "utf8") === ten).toBe(true);
  const extra = "z".repeat(55);
  await page.keyboard.insertText(extra);
  await expect(status).toHaveText("저장 실패", { timeout: 10_000 });
  await expect(page.getByText("문서가 허용 크기를 넘었습니다.", { exact: false })).toBeVisible();
  expect((await held(page)).text === "0123456789" + extra + body).toBe(true);
  expect(readFileSync(file, "utf8") === ten).toBe(true);
  await page.keyboard.press("Backspace");
  await expect(status).toContainText("저장됨", { timeout: 10_000 });
  expect(readFileSync(file, "utf8") === "0123456789" + extra.slice(1) + body).toBe(true);
  await go(page, "over.md");
  await expect(page.getByText("노트가 2 MiB를 넘어 읽기 전용으로 엽니다.")).toBeVisible();
  for (const mode of ["편집", "원문", "읽기"] as const) await expect(button(page, mode)).toBeDisabled();
  await expect(editor(page)).toHaveAttribute("aria-readonly", "true");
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

test("an attachment and every blocked or missing picture are the same in editing and reading", async ({
  page,
  stack,
}) => {
  const external: string[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol !== "data:" && url.hostname !== "127.0.0.1") external.push(url.origin);
  });
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAX+XDSwAAAABJRU5ErkJggg==";
  write(stack, "첨부/pic.png", Buffer.from(png, "base64"));
  const targets = [
    "첨부/pic.png",
    "missing.png",
    "../../outside.png",
    "http://example.invalid/x",
    "//example.invalid/x",
    "data:image/png;base64,AAAA",
  ];
  write(stack, "그림.md", targets.map((src, i) => `![그림${i}](${src})`).join("\n\n"));
  await open(page, stack, "그림.md");
  const content = async (root: ReturnType<typeof editor>) => {
    await expect(root.locator("img")).toHaveCount(1);
    await expect(root.locator("img")).toHaveJSProperty("naturalWidth", 1);
    const missing = root.locator(".md-image-missing");
    await expect(missing).toHaveCount(5);
    return { src: await root.locator("img").getAttribute("src"), reasons: await missing.allTextContents() };
  };
  const edited = await content(editor(page));
  expect(edited.src).toBe("data:image/png;base64," + png);
  await choose(page, "읽기");
  expect(await content(reading(page))).toEqual(edited);
  expect(external).toEqual([]);
});

test("a database follows the files in the reading view without writing them", async ({ page, stack }) => {
  const definition = readFileSync(resolve("../crates/notes/tests/fixtures/default-definition.txt"), "utf8");
  const source = "# 운영\n\n~~~devbox-db\n" + definition + "~~~\n";
  const db = write(stack, "운영.md", source);
  const note = (id: string, status: string) =>
    `---\ntitle: 점검 ${id}\ndevbox-row: ops/${id}\nstatus: ${status}\n---\n본문 ${id}\n`;
  const files = ["c", "a", "b"].map((id) => write(stack, id + ".md", note(id, "todo")));
  const hashes = () => [db, ...files].map((file) => createHash("sha256").update(readFileSync(file)).digest("hex"));
  const before = hashes();
  await open(page, stack, "운영.md");
  await choose(page, "읽기");
  const grid = reading(page).getByRole("grid");
  const titles = grid.getByRole("button");
  await expect(titles).toHaveText(["점검 a", "점검 b", "점검 c"]);
  const first = grid.getByRole("row").nth(1);
  await first.getByRole("gridcell").nth(1).focus();
  // Time the DOM update itself. The last Playwright poll can precede the one-second deadline.
  const timing = await first.evaluateHandle((row) => {
    const seen = { at: 0 };
    const observer = new MutationObserver(() => {
      if (!row.textContent?.includes("완료")) return;
      seen.at = Date.now();
      observer.disconnect();
    });
    observer.observe(row, { subtree: true, characterData: true, childList: true });
    return seen;
  });
  const wrote = Date.now();
  write(stack, "a.md", note("a", "done"));
  await expect(first).toContainText("완료");
  const elapsed = (await timing.evaluate((seen) => seen.at)) - wrote;
  expect(elapsed).toBeGreaterThanOrEqual(0);
  expect.soft(elapsed).toBeLessThanOrEqual(1000);
  await expect(first.getByRole("gridcell").nth(1)).toBeFocused();
  write(stack, "a.md", note("a", "todo"));
  await expect(first).toContainText("할 일");
  await reading(page).focus();
  write(stack, "운영.md", source.replace('"version": 1', '"version": !'));
  await expect(reading(page)).toContainText(/JSON으로 읽을 수 없습니다\. \(\d+번째 줄\)/);
  write(stack, "운영.md", source);
  await expect(titles).toHaveText(["점검 a", "점검 b", "점검 c"]);
  await titles.nth(1).click();
  await expect(reading(page)).toContainText("본문 b");
  expect(hashes()).toEqual(before);
});

test("a pointer transfer inside a database keeps the pending drawing until focus leaves", async ({ page, stack }) => {
  const definition = readFileSync(resolve("../crates/notes/tests/fixtures/default-definition.txt"), "utf8");
  const source = (task: string) => `- [ ] ${task}\n\n~~~devbox-db\n${definition}~~~\n`;
  write(stack, "보기.md", source("앞의 일"));
  await open(page, stack, "보기.md");
  await choose(page, "읽기");
  const read = reading(page);
  const preview = read.locator("[data-preview]");
  const first = read.getByRole("tab", { name: "전체" });
  const second = read.getByRole("tab", { name: "상태별" });
  await first.click();
  await expect(first).toBeFocused();
  const old = read.getByRole("checkbox", { name: "앞의 일" });
  await expect(old).toBeEnabled();
  const changes = await preview.evaluateHandle((root) => {
    const state = { count: 0 };
    const observer = new MutationObserver((records) => {
      for (const record of records)
        if ([...record.addedNodes].some((node) => node instanceof HTMLUListElement)) state.count++;
    });
    observer.observe(root, { childList: true });
    return { state, observer };
  });
  write(stack, "보기.md", source("바뀐 일"));
  await expect(preview).toHaveAttribute("aria-busy", "true");
  await expect(old).toBeDisabled();
  await second.click();
  await expect(second).toBeFocused();
  await expect(second).toHaveAttribute("aria-selected", "true");
  await expect(old).toBeDisabled();
  await read.focus();
  await expect(read.getByRole("checkbox", { name: "바뀐 일" })).toBeEnabled();
  await frames(page);
  expect(
    await changes.evaluate(({ state, observer }) => {
      observer.disconnect();
      return state.count;
    }),
  ).toBe(1);
});

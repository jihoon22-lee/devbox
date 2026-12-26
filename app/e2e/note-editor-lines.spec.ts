/** New text on an empty line of the edit view stands apart from the blocks around it, and Enter in lists and quotes. */
import { call, type EditorPage, expect, test } from "./editor-page";

const inLine = (text: string) => text.replaceAll("\n", "⏎");
const lines = (text: string) => text.replaceAll("⏎", "\n");
const marked = async (editor: EditorPage) => inLine(await call(editor, "marked"));
const TABLE = "| 이름 | 값 |⏎|---|---|⏎| 서버 | 1 |";

type Case = [note: string, steps: string[], want: string];
type Edit = { before: string; step: string };

/** Record the exact text before each independent edit. Cursor motion stays with the preceding input. */
async function act(editor: EditorPage, steps: readonly string[], where: string) {
  const { page, ime } = editor;
  const edits: Edit[] = [];
  let syllables = 0;
  for (const step of steps) {
    if (step !== "<ArrowDown>") {
      if (edits.length) await call(editor, "breakHistory");
      edits.push({ before: (await editor.read()).text, step });
    }
    if (step.startsWith("<")) await page.keyboard.press(step.slice(1, -1));
    else if (step.startsWith("paste:")) {
      await page.evaluate((text) => navigator.clipboard.writeText(text), lines(step.slice(6)));
      await page.keyboard.press("Control+v");
    } else {
      syllables += step.match(/[가-힣]/g)?.length ?? 0;
      await ime.type(step, { finish: false });
      if (/[가-힣]$/.test(step))
        expect(await editor.read(), where).toMatchObject({ starts: syllables, ends: syllables - 1 });
      await ime.commit();
    }
    expect(await editor.read(), where).toMatchObject({ starts: syllables, ends: syllables, failed: 0 });
  }
  return edits;
}

async function tryAll(editor: EditorPage, cases: readonly Case[]) {
  await editor.page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("");
  for (const [note, steps, want] of cases) {
    const where = `${steps.join(" ")} in ${note}`;
    await call(editor, "put", lines(note));
    const edits = await act(editor, steps, where);
    await expect.poll(() => marked(editor), { message: where, timeout: 3000 }).toBe(want);
    for (const { before, step } of edits.reverse()) {
      if (step.length === 1 || step.startsWith("<") || step.startsWith("paste:"))
        expect(await call(editor, "undoOnce"), `undo ${step}: ${where}`).toBe(before);
      else await undoWord(editor, before, where);
    }
  }
}

const letters = (text: string) => text.replaceAll("\n", "").length;
/** Slow typing can span several history groups, but a blank line is never taken back by itself. */
async function undoWord(editor: EditorPage, before: string, where: string) {
  let text = (await editor.read()).text;
  for (let left = 20; left && text !== before; left--) {
    const next = await call(editor, "undoOnce");
    expect(letters(next), `a step of its own: ${where}`).toBeLessThan(letters(text));
    text = next;
  }
  expect(text, `undone: ${where}`).toBe(before);
}
const TWICE = ["<Enter>", "<Enter>"];

test("text right below a list, a quote or a table is a text of its own", async ({ editor }) => {
  await tryAll(editor, [
    ["- 가⏎- 나¦⏎⏎다음", [...TWICE, "새 글"], "- 가⏎- 나⏎⏎새 글¦⏎⏎다음"],
    ["- 가⏎¦⏎다음", ["글"], "- 가⏎⏎글¦⏎다음"],
    ["- 가⏎¦⏎다음", ["abc"], "- 가⏎⏎abc¦⏎다음"],
    ["> [!NOTE] 제목⏎> 본문⏎¦", ["새 글"], "> [!NOTE] 제목⏎> 본문⏎⏎새 글¦"],
    [`${TABLE}⏎¦⏎다음`, ["글"], `${TABLE}⏎⏎글¦⏎다음`],
    ["- 가⏎¦⏎다음", ["paste:붙인⏎글"], "- 가⏎⏎붙인⏎글¦⏎다음"],
    ["1. 가⏎¦⏎2. 나", ["paste:붙인⏎글"], "1. 가⏎⏎붙인⏎글¦⏎⏎2. 나"],
    ["- 가⏎¦", ["2026년"], "- 가⏎⏎2026년¦"],
    ["¦⏎    return 1", ["paste:- a⏎- b"], "- a⏎- b¦⏎⏎    return 1"],
    ["- 가⏎이어진 글⏎¦", ["2", "<Backspace>", "<Backspace>"], "- 가⏎이어진 글¦"],
    // Taken back and typed again.
    ["- 가⏎¦⏎", ["글", "<Backspace>", "글"], "- 가⏎⏎글¦⏎"],
  ]);
});

test("the block below does not become a part of the text", async ({ editor }) => {
  await tryAll(editor, [
    ["1. 가¦⏎2. 나⏎3. 다", [...TWICE, "글"], "1. 가⏎⏎글¦⏎⏎2. 나⏎3. 다"],
    ["첫 문단⏎¦⏎---", ["글"], "첫 문단⏎글¦⏎⏎---"],
    ["첫 문단⏎¦⏎---", ["a"], "첫 문단⏎a¦⏎⏎---"],
    ["가⏎⏎¦⏎===⏎", ["글"], "가⏎⏎글¦⏎⏎===⏎"],
    ["가⏎⏎¦⏎    코드⏎", ["글"], "가⏎⏎글¦⏎⏎    코드⏎"],
    // These are read by themselves as they are, and a text that was there goes on with the new one.
    ["가⏎⏎¦⏎나⏎", ["글"], "가⏎⏎글¦⏎나⏎"],
    ["가⏎⏎¦⏎- 나⏎", ["글"], "가⏎⏎글¦⏎- 나⏎"],
    ["- 가⏎¦⏎## 제목⏎", ["글"], "- 가⏎⏎글¦⏎## 제목⏎"],
  ]);
});

test("what goes on with the block above, or may still, is left alone", async ({ editor }) => {
  await tryAll(editor, [
    ["- 가⏎¦", ["- 나"], "- 가⏎- 나¦"],
    ["1. 가⏎¦", ["2. 나"], "1. 가⏎2. 나¦"],
    ["> 본문⏎¦", ["> 둘째"], "> 본문⏎> 둘째¦"],
    [`${TABLE}⏎¦`, ["| x"], `${TABLE}⏎| x¦`],
    // Each case puts another note in the place of the former one: what stands there now was not begun by the user.
    ["- 가⏎이어진 글¦", ["더"], "- 가⏎이어진 글더¦"],
    ["- 가⏎  ¦", ["글"], "- 가⏎  글¦"],
    ["```py⏎a = 1⏎¦⏎# 주석⏎```", ["글"], "```py⏎a = 1⏎글¦⏎# 주석⏎```"],
    ["1. 가⏎¦⏎2. 나", ["/제목"], "1. 가⏎/제목¦⏎2. 나"],
    // It is text once a blank is typed, or the cursor is on another line.
    ["- 가⏎¦⏎다음", ["/경로 "], "- 가⏎⏎/경로 ¦⏎다음"],
    ["- 가⏎¦⏎⏎다음", ["/경로", "<ArrowDown>"], "- 가⏎⏎/경로⏎¦⏎다음"],
    ["- 가⏎¦⏎⏎다음", ["2", "<ArrowDown>"], "- 가⏎⏎2⏎¦⏎다음"],
    ["- 가⏎¦⏎⏎다음", ["-", "<ArrowDown>"], "- 가⏎-⏎¦⏎다음"],
  ]);
});

test("Enter leaves a list step by step, and Shift+Enter breaks the line in the text", async ({ editor }) => {
  await tryAll(editor, [
    ["- 가⏎  - 나¦⏎", [...TWICE, "다"], "- 가⏎  - 나⏎- 다¦⏎"],
    ["1. [ ] 가¦", ["<Shift+Enter>", "둘째"], "1. [ ] 가⏎   둘째¦"],
    ["> 가¦", ["<Shift+Enter>", "둘째"], "> 가⏎> 둘째¦"],
    ["> - 가¦", ["<Shift+Enter>", "둘째"], "> - 가⏎>   둘째¦"],
    ["글¦⏎", ["<Shift+Enter>", "둘째"], "글⏎둘째¦⏎"],
  ]);
});

test("the lists of notes and of blocks have Enter and the arrows first", async ({ editor }) => {
  const { page, ime } = editor;
  await editor.open("", { views: true });
  for (const before of ["- ", "- [ ] ", "> "]) {
    await call(editor, "put", `${before}¦`);
    await ime.type("[[배포");
    const notes = page.locator(".cm-tooltip-autocomplete [role=option]");
    await expect(notes, before).toHaveCount(2);
    const second = await notes.nth(1).locator(".cm-completionLabel").textContent();
    // CodeMirror takes no key in the first moment.
    await page.waitForTimeout(100);
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(notes).toHaveCount(0);
    expect((await marked(editor)).replaceAll("¦", ""), before).toBe(`${before}[[${second}]]`);
  }
  const blocks = page.getByRole("listbox", { name: "넣을 블록" });
  for (const [note, want] of [
    ["1. 가⏎¦⏎2. 나", "1. 가⏎## ¦⏎2. 나"],
    ["> ¦", "> ## ¦"],
  ] as const) {
    await call(editor, "put", lines(note));
    await ime.type("/제목");
    await expect(blocks).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    expect(await marked(editor)).toBe(want);
    expect(inLine(await call(editor, "undoOnce"))).toBe(note.replace("¦", "/제목"));
  }
  expect((await editor.read()).failed).toBe(0);
});

test("in the source view a line is what is typed", async ({ editor }) => {
  await editor.open("", { views: true });
  await editor.page.getByRole("button", { name: "원문", exact: true }).click();
  await call(editor, "put", lines("- 가⏎¦⏎---"));
  await editor.ime.type("글", { finish: false });
  expect(await editor.read()).toMatchObject({ starts: 1, ends: 0 });
  await editor.ime.commit();
  expect(await editor.read()).toMatchObject({ starts: 1, ends: 1, failed: 0 });
  expect(await marked(editor)).toBe("- 가⏎글¦⏎---");
  expect(inLine(await call(editor, "undoOnce"))).toBe("- 가⏎⏎---");
});

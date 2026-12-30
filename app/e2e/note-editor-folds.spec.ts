/**
 * Folded headings and callouts, and the properties of a note in the edit view: what keys, the pointer and a
 * deletion do there.
 */
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator } from "@playwright/test";
import { call, type EditorPage, expect, test } from "./editor-page";
import { Ime } from "./ime";
import { test as withDaemon } from "./support";
import { at } from "./themes";

const inLine = (text: string) => text.replaceAll("\n", "⏎");
const lines = (text: string) => text.replaceAll("⏎", "\n");
async function press({ page }: EditorPage, keys: string) {
  for (const key of keys.split(" ").filter(Boolean)) await page.keyboard.press(key);
}
/** The text with its cursor, in one line. */
const marked = async (editor: EditorPage) => inLine(await call(editor, "marked"));
async function boxOf(node: Locator) {
  const { x, y, width, height } = (await node.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  return { x, y, right: x + width, bottom: y + height, middle: y + height / 2 };
}
/** The first line with this text. */
const lineOf = ({ page }: EditorPage, text: string) => page.locator(".cm-line", { hasText: text }).first();
/** The button of the line with this text. */
const button = (editor: EditorPage, text: string) => lineOf(editor, text).locator(".cm-note-fold");
/** The headings and callouts that hide something now, without their marks. */
const folded = ({ page }: EditorPage) =>
  page
    .locator(".cm-line", { has: page.locator(".cm-note-fold[aria-expanded=false]") })
    .evaluateAll((all) => all.map((line) => line.textContent?.replace(/^(#+|> \[!\w+\][+-]) /, "")));

const HIDDEN = `앞 글⏎⏎| 가 | 나 |⏎| - | - |⏎| 다 | 라 |⏎⏎![그림](pic.png)⏎⏎> [!NOTE] 안내⏎> 안내 글⏎⏎\`\`\`js⏎${"const a = 1;⏎".repeat(30)}\`\`\`⏎⏎## 안쪽⏎깊은 글⏎`;
const NOTE = `# 접는 제목⏎${HIDDEN}# 다음 제목⏎다음 글⏎`;
const FOLD = "Control+Shift+BracketLeft";
/** With the cursor in the folded heading: the keys, the cursor then, and whether the heading is still folded. */
const KEYS: [string, string, boolean?][] = [
  // As far right as before, where the `#` is not seen.
  ["ArrowDown", "# 접는 제목⏎…⏎# 다음 ¦제목"],
  ["ArrowDown ArrowUp", "# 접는 ¦제목⏎…⏎# 다음 제목"],
  ["End", "# 접는 제목¦⏎…⏎# 다음 제목"],
  ["End ArrowRight", "# 접는 제목⏎…⏎¦# 다음 제목"],
  ["End Control+ArrowRight", "# 접는 제목⏎…⏎¦# 다음 제목"],
  ["End ArrowRight ArrowLeft", "# 접는 제목¦⏎…⏎# 다음 제목"],
  ["End ArrowRight Control+ArrowLeft", "# 접는 제목¦⏎…⏎# 다음 제목"],
  ["Shift+ArrowDown", "# 접¦는 제목⏎…⏎# 다음 ¦제목"],
  ["Shift+End", "# 접¦는 제목¦⏎…⏎# 다음 제목"],
  ["End Shift+ArrowRight", "# 접는 제목¦⏎…⏎¦# 다음 제목"],
  ["End ArrowRight Shift+ArrowLeft", "# 접는 제목¦⏎…⏎¦# 다음 제목"],
  ["ArrowDown Shift+ArrowUp", "# 접는 ¦제목⏎…⏎# 다음 ¦제목"],
  // Nothing is deleted: what is hidden shows.
  ["End Delete", "# 접는 제목¦⏎…⏎# 다음 제목", false],
  ["End Control+Delete", "# 접는 제목¦⏎…⏎# 다음 제목", false],
  ["End ArrowRight Backspace", "# 접는 제목⏎…⏎¦# 다음 제목", false],
  ["End ArrowRight Control+Backspace", "# 접는 제목⏎…⏎¦# 다음 제목", false],
  ["End Backspace", "# 접는 제¦⏎…⏎# 다음 제목"],
  ["Shift+End Delete", "# 접¦⏎…⏎# 다음 제목"],
  ["Control+Shift+BracketRight", "# 접¦는 제목⏎…⏎# 다음 제목", false],
  ["End Enter", "# 접는 제목⏎¦⏎…⏎# 다음 제목", false],
  ["Control+a Delete", "¦"],
];

test("each key goes over what a heading hides, and none of them deletes it unseen", async ({ editor }) => {
  await editor.open("");
  for (const [keys, want, stays = true] of KEYS) {
    await call(editor, "put", lines(NOTE).replace("접는", "접¦는"));
    await press(editor, `${FOLD} ${keys}`);
    const rest = NOTE.slice(NOTE.indexOf("다음 제목") + 5);
    const is = (await marked(editor)).replace(HIDDEN.slice(0, -1), "…").replace(rest, "");
    expect.soft(is, keys).toBe(want);
    if (want !== "¦") expect.soft((await folded(editor)).length, `${keys}: folded`).toBe(stays ? 1 : 0);
  }
  for (const [keys, want] of [
    ["Control+End", "# 제목¦⏎본문"],
    ["Control+Shift+End", "# 제¦목⏎본문¦"],
    ["End ArrowRight", "# 제목¦⏎본문"],
    ["End ArrowDown", "# 제목¦⏎본문"],
    ["End Shift+ArrowDown", "# 제목¦⏎본문"],
  ] as const) {
    await call(editor, "put", lines("# 제¦목⏎본문"));
    await press(editor, `${FOLD} ${keys}`);
    expect.soft(await marked(editor), keys).toBe(want);
    expect.soft(await folded(editor), keys).toEqual(["제목"]);
  }
  expect((await editor.read()).failed).toBe(0);
});

/** Beside a button: the end and the start of a heading, one without a text, and the end of a folded one. */
const PLACES: [string, string, string][] = [
  ["# 제목¦⏎글⏎", "", "# 제목한글 하나¦⏎글⏎"],
  ["# ¦제목⏎글⏎", "", "# 한글 하나¦제목⏎글⏎"],
  ["# ¦⏎글⏎", "", "# 한글 하나¦⏎글⏎"],
  ["# 제목¦⏎글⏎⏎둘⏎", FOLD, "# 제목한글 하나¦⏎글⏎⏎둘⏎"],
];
for (const pointer of [false, true])
  test(`syllables beside a button are composed as anywhere else${pointer ? ", under the pointer" : ""}`, async ({
    editor,
  }) => {
    await editor.open("");
    for (const [note, keys, want] of PLACES) {
      await call(editor, "put", lines(note));
      if (pointer) {
        const { x, middle } = await boxOf(editor.page.locator(".cm-line").first());
        await editor.page.mouse.move(x + 200, middle);
      } else await editor.page.mouse.move(0, 0);
      await press(editor, keys);
      await editor.ime.type("한글 하나");
      const { starts, ends, failed } = await editor.read();
      expect.soft(await marked(editor), note).toBe(want);
      expect.soft([starts, failed], note).toEqual([ends, 0]);
      expect.soft(starts, note).toBe(4);
      expect.soft(await folded(editor), note).toEqual(keys ? ["제목한글 하나"] : []);
    }
  });

const fold = (editor: EditorPage) => press(editor, FOLD);
/** A place in the row of the line with this text, `beside` its last letter. */
async function besideOf(editor: EditorPage, text: string) {
  const { text: note } = await editor.read();
  const letter = await call(editor, "letter", note.indexOf(text) + text.length - 1);
  return { x: letter.left + 120, y: letter.middle };
}

test("the pointer selects a folded heading as far as it is seen", async ({ editor }) => {
  const { mouse } = editor.page;
  await editor.open("");
  const put = async () => {
    await call(editor, "put", lines(`위의 글⏎⏎${NOTE.replace("접는", "접¦는")}`));
    await fold(editor);
    return besideOf(editor, "접는 제목");
  };
  const text = NOTE.replace("다음 글⏎", "");
  const is = async () => (await marked(editor)).replace(HIDDEN, "…⏎").replace("다음 글⏎", "");
  const seen = `위의 글⏎⏎${text.replace(HIDDEN, "…⏎")}`;

  let { x, y } = await put();
  await mouse.click(x, y);
  expect(await is()).toBe(seen.replace("제목⏎…", "제목¦⏎…"));
  await editor.ime.type("의");
  expect((await editor.read()).text).toContain("# 접는 제목의\n앞 글");
  expect(await folded(editor)).toEqual(["접는 제목의"]);

  ({ x, y } = await put());
  await mouse.click(x - 140, y, { clickCount: 3 });
  expect(await is()).toBe(seen.replace("# 접는 제목", "¦# 접는 제목¦"));
  await press(editor, "Delete");
  expect((await editor.read()).text).toContain("위의 글\n\n\n앞 글");

  ({ x, y } = await put());
  const above = await call(editor, "letter", 0);
  await mouse.move(above.left + 1, above.middle);
  await mouse.down();
  await mouse.move(x, y, { steps: 4 });
  await mouse.up();
  expect(await is()).toBe(`¦${seen.replace("제목⏎…", "제목¦⏎…")}`);
  expect((await folded(editor)).length).toBe(1);
});

test("a copy of all has what is folded, and a deletion of it comes back with one undo", async ({ editor }) => {
  const { page } = editor;
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await editor.open("");
  const note = lines(NOTE);
  await call(editor, "put", note.replace("접는", "접¦는"));
  await fold(editor);
  await press(editor, "Control+a");
  expect((await folded(editor)).length).toBe(1);
  await press(editor, "Control+c");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(note);
  await press(editor, "Delete");
  expect((await editor.read()).text).toBe("");
  expect(await call(editor, "undoOnce")).toBe(note);
});

test("the button folds with the cursor in the text, and a search or the source view does as it should", async ({
  editor,
}) => {
  const { page } = editor;
  await editor.open("", { views: true });
  await call(editor, "put", lines(NOTE).replace("깊은", "깊¦은"));
  const heading = lineOf(editor, "안쪽");
  await expect(button(editor, "안쪽")).toBeHidden();
  await heading.hover();
  await expect(button(editor, "안쪽")).toHaveAccessibleName("접기");
  const { height } = (await heading.boundingBox()) ?? { height: 0 };
  await button(editor, "안쪽").click();
  await page.mouse.move(0, 0);
  await expect(button(editor, "안쪽")).toBeVisible();
  await expect(button(editor, "안쪽")).toHaveAccessibleName("펴기");
  expect((await heading.boundingBox())?.height).toBe(height);
  expect(await marked(editor)).toContain("## 안쪽¦⏎깊은");
  await expect(page.locator(".cm-content")).toBeFocused();
  // It stays folded over the source view, where all of the text is seen.
  await page.getByRole("button", { name: "원문", exact: true }).click();
  await expect(lineOf(editor, "깊은")).toBeVisible();
  await page.getByRole("button", { name: "편집", exact: true }).click();
  expect(await folded(editor)).toEqual(["안쪽"]);

  await page.locator(".cm-content").focus();
  await press(editor, "Control+Home Control+f");
  await page.keyboard.type("깊은");
  // CodeMirror reads the field when a key comes up.
  await press(editor, "Shift Enter");
  await expect(lineOf(editor, "깊은")).toBeVisible();
  expect(await folded(editor)).toEqual([]);
  await press(editor, "Escape Control+Home");
  expect(await folded(editor)).toEqual(["안쪽"]);
  await button(editor, "안쪽").click();
  expect(await folded(editor)).toEqual([]);

  await call(editor, "put", lines("# A¦⏎body"));
  await fold(editor);
  expect(await folded(editor)).toEqual(["A"]);
  await press(editor, "Control+f Control+a");
  await page.keyboard.type("A\\nbody");
  await press(editor, "Shift Enter");
  expect(await marked(editor)).toBe("# ¦A⏎body¦");
  await expect(lineOf(editor, "body")).toBeVisible();
  expect(await folded(editor)).toEqual([]);
  await press(editor, "Escape Control+Home");
  expect(await folded(editor)).toEqual(["A"]);
  expect((await editor.read()).failed).toBe(0);
});

test("a button pressed while a syllable is composed folds when it is done", async ({ editor }) => {
  await editor.open("");
  await call(editor, "put", lines("# 가⏎글¦⏎"));
  await editor.ime.type("의", { finish: false });
  await lineOf(editor, "가").hover();
  await button(editor, "가").click();
  await editor.ime.commit();
  await expect.poll(() => folded(editor)).toEqual(["가"]);
  const { starts, ends } = await editor.read();
  expect([starts, ends]).toEqual([1, 1]);
  expect(await marked(editor)).toBe("# 가¦⏎글의⏎");
});

test("the list of notes takes the arrow keys on a folded heading", async ({ editor }) => {
  await editor.open("", { views: true, notes: ["가나", "가다", "가라"] });
  await call(editor, "put", lines("# 제목 ¦⏎글⏎⏎# 다음⏎"));
  await fold(editor);
  await editor.page.keyboard.type("[[");
  await editor.ime.type("가");
  const list = editor.page.locator(".cm-tooltip-autocomplete");
  await expect(list.locator("li")).toHaveCount(3);
  // CodeMirror takes no key of a list that has just come up.
  await editor.page.waitForTimeout(100);
  await press(editor, "ArrowDown Enter");
  expect(await marked(editor)).toBe("# 제목 [[가다]]¦⏎글⏎⏎# 다음⏎");
  expect((await folded(editor)).length).toBe(1);
});

test("a block dropped below a folded heading is seen there, and its menu moves one over it", async ({ editor }) => {
  const { page } = editor;
  const note = "위의 글⏎⏎# 가¦⏎하나⏎⏎둘⏎⏎# 나⏎셋⏎";
  await editor.open("", { views: true });
  await call(editor, "put", lines(note));
  await fold(editor);
  const { right, middle } = await boxOf(lineOf(editor, "위의 글"));
  await page.mouse.move(right - 40, middle);
  const grip = page.getByTitle("누르면 블록 메뉴, 끌면 옮기기");
  await grip.hover();
  await page.mouse.down();
  const next = await boxOf(lineOf(editor, "나"));
  await page.mouse.move(next.x + 60, next.y + 4, { steps: 4 });
  const drop = await boxOf(page.locator(".cm-note-drop"));
  expect(Math.abs(drop.y - next.y)).toBeLessThan(6);
  await page.mouse.up();
  expect(await marked(editor)).toBe("# 가¦⏎하나⏎⏎둘⏎⏎위의 글⏎⏎# 나⏎셋⏎");
  expect(await folded(editor)).toEqual([]);

  await call(editor, "put", lines(note));
  await fold(editor);
  await press(editor, "ArrowDown ContextMenu");
  await page.getByRole("menuitem", { name: "위로 옮기기" }).click();
  expect(await marked(editor)).toBe("위의 글⏎⏎# 가⏎하나⏎⏎# 나¦⏎⏎둘⏎⏎셋⏎");
  await expect(lineOf(editor, "나")).toBeVisible();
});

test("a callout is folded as its sign says, and by the button and the two keys", async ({ editor }) => {
  const { page } = editor;
  const note = "앞 글⏎⏎> [!TIP]- 접는 안내⏎> 숨은 글⏎> - 하나⏎⏎뒤 글⏎";
  await editor.open(lines(note));
  const inside = lineOf(editor, "숨은 글");
  expect(await folded(editor)).toEqual(["접는 안내"]);
  await expect(inside).toHaveCount(0);
  await button(editor, "접는 안내").click();
  await expect(inside).toHaveText("숨은 글");
  expect(await folded(editor)).toEqual([]);

  const { x, middle } = await boxOf(inside);
  await page.mouse.click(x + 200, middle);
  await fold(editor);
  expect(await folded(editor)).toEqual(["접는 안내"]);
  expect(await marked(editor)).toBe(note.replace("안내⏎", "안내¦⏎"));
  await editor.ime.type("의");
  await press(editor, "ArrowDown ArrowUp End");
  expect(await marked(editor)).toBe(note.replace("안내⏎", "안내의¦⏎"));
  expect((await folded(editor)).length).toBe(1);
  await press(editor, "Control+Shift+BracketRight");
  await expect(inside).toBeVisible();
  // A deletion beside it shows it.
  await fold(editor);
  await press(editor, "ArrowDown Home Backspace");
  expect(await folded(editor)).toEqual([]);
  const { text, starts, ends, failed } = await editor.read();
  expect([inLine(text), starts, ends, failed]).toEqual([note.replace("안내⏎", "안내의⏎"), 1, 1, 0]);
});

const FRONT = "---⏎title: 장애 기록⏎tags:⏎  - 하나⏎  - 둘⏎---⏎";
const properties = ({ page }: EditorPage) => page.locator(".cm-note-properties");
test("the properties are one line, and open at a press and at the cursor", async ({ editor }) => {
  const { page } = editor;
  await editor.open(lines(`${FRONT}첫 글⏎`));
  await expect(properties(editor)).toHaveText("속성title 장애 기록 · tags 하나, 둘");
  const { x, middle } = await boxOf(properties(editor));
  await page.mouse.move(x + 200, middle);
  await page.mouse.down();
  await expect(properties(editor)).toBeVisible();
  await page.mouse.up();
  await expect(properties(editor)).toHaveCount(0);
  expect(await marked(editor)).toBe(`${FRONT.replace("title", "¦title")}첫 글⏎`);
  await editor.ime.type("새 ");
  // The text below goes up when it closes, but not under a button that is held.
  const text = await boxOf(lineOf(editor, "첫 글"));
  await page.mouse.move(text.x + 20, text.middle);
  await page.mouse.down();
  expect((await boxOf(lineOf(editor, "첫 글"))).y).toBe(text.y);
  await page.mouse.up();
  await expect(properties(editor)).toHaveText("속성새 title 장애 기록 · tags 하나, 둘");
  await press(editor, "Home ArrowUp");
  expect(await marked(editor)).toBe(
    `${FRONT.replace("title", "새 title").replace("---⏎", "---⏎").slice(0, -4)}¦---⏎첫 글⏎`,
  );
  await press(editor, "ArrowDown");
  await expect(properties(editor)).toHaveCount(1);
  expect((await editor.read()).failed).toBe(0);
});

test("a note that is only read folds, and its properties stay one line", async ({ editor }) => {
  await editor.open(lines(`${FRONT}# 가⏎글⏎`), { readOnly: true });
  await properties(editor).click();
  await expect(properties(editor)).toHaveCount(1);
  await lineOf(editor, "가").hover();
  await button(editor, "가").click();
  expect(await folded(editor)).toEqual(["가"]);
  await button(editor, "가").click();
  expect(await folded(editor)).toEqual([]);
});

withDaemon("a row keeps its properties through selection, composition, saves and undo", async ({ page, stack }) => {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const dir = join(stack.home, "notes");
  mkdirSync(dir, { recursive: true });
  const definition = {
    version: 1,
    id: "ops",
    fields: [
      {
        key: "state",
        name: "상태",
        type: "status",
        options: [
          { name: "진행 중", value: "doing" },
          { name: "완료", value: "done" },
        ],
      },
    ],
    views: [{ id: "all", name: "전체", type: "table", columns: ["state"], filters: [], sort: [] }],
  };
  writeFileSync(join(dir, "ops.md"), "~~~devbox-db\n" + JSON.stringify(definition) + "\n~~~\n");
  const file = join(dir, "row.md");
  const before = "---\ndevbox-row: ops/a\nstate: doing\n---\n";
  const after = before.replace("doing", "done");
  const disk = () => readFileSync(file, "utf8");
  writeFileSync(file, before + "본문");
  await page.goto(at("/notes", stack.gatewayUrl) + "&path=row.md");
  const editor = page.getByRole("textbox", { name: "노트 편집기" });
  const row = page.getByRole("region", { name: "행 속성" });
  await expect(row).toBeVisible({ timeout: 15000 });
  const save = async (expected: string) => {
    await page.keyboard.press("Control+s");
    await expect.poll(disk).toBe(expected);
    // Delete and cut save the same bytes. Wait for this editor's acknowledgement too.
    await expect(page.getByRole("status", { name: "저장 상태" })).toHaveAttribute("data-state", "Clean");
  };
  const body = editor.locator(".cm-line", { hasText: "본문" });
  await body.click();
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Backspace");
  const ime = new Ime(page, await page.context().newCDPSession(page));
  await ime.type("한");
  await expect(body).toHaveText("한본문");
  await row.getByRole("button", { name: /상태.*진행 중/ }).click();
  await page.getByRole("option", { name: /완료/ }).click();
  await expect.poll(disk).toBe(after + "한본문");
  await expect(row.getByRole("button", { name: /상태.*완료/ })).toHaveAttribute("aria-disabled", "false");
  await body.click();
  await page.keyboard.press("End");
  await ime.type("글");
  await save(after + "한본문글");
  for (let i = 0; i < 3; i++) await page.keyboard.press("Control+z");
  await save(after + "본문");
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("본문");
  for (const [key, expected] of [
    ["x", "x"],
    ["Delete", ""],
    ["Control+x", ""],
    ["Control+v", "붙임"],
  ] as const) {
    if (key === "Control+v") await page.evaluate(() => navigator.clipboard.writeText("붙임"));
    await page.keyboard.press("Control+a");
    await page.keyboard.press(key);
    if (key === "Control+x") expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("본문");
    await expect(editor.locator(".cm-line").last()).toHaveText(expected);
    await save(after + expected);
    await page.keyboard.press("Control+z");
    await expect(body).toHaveText("본문");
  }
  await page.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "원문", exact: true }).click();
  await expect(row).toHaveCount(0);
  await editor.click();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(after + "본문");
});

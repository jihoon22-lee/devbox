/** Sending logs and conversation text with the real daemon and browser selection. */
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { log, openChat } from "./chatScreen";
import { Ime } from "./ime";
import { startChat, useWords } from "./measure";
import { expect, test } from "./support";

test.use({ runtimeEnabled: true });

const LINES = ["start", "ERROR disk one", "ERROR disk two", "end of the run"] as const;
const pane = (page: Page, key: string) => page.locator(`[data-workbench] [data-pane-target="${key}"]`);
const dialog = (page: Page) => page.getByRole("dialog", { name: "노트로 보내기" });
const field = (page: Page) => dialog(page).getByRole("textbox", { name: "넣을 글" });
const times = (text: string, part: string) => text.split(part).length - 1;

/** Where the letters of a line begin and end. */
async function lettersOf(line: Locator) {
  const box = await line.boundingBox();
  if (!box) throw new Error("The line is not on the screen");
  return { left: box.x + 1, right: box.x + box.width - 1, y: box.y + box.height / 2 };
}
/** Drags from the first letter of a line to the last one of another. */
async function drag(page: Page, from: Locator, to: Locator) {
  const [start, end] = [await lettersOf(from), await lettersOf(to)];
  await page.mouse.move(start.left, start.y);
  await page.mouse.down();
  await page.mouse.move(start.left + 8, start.y);
  await page.mouse.move(end.right, end.y, { steps: 4 });
  await page.mouse.up();
}
async function send(page: Page, on: Locator) {
  await on.click({ button: "right" });
  await page.getByRole("menuitem", { name: "노트로 보내기" }).click();
  await expect(field(page)).not.toHaveValue("");
}

test.describe("conversation", () => {
  test.use({ runtimeEnabled: false });

  test("a selection and the whole answer share a preview, and only the confirmed text is written", async ({
    page,
    stack,
  }) => {
    useWords(stack);
    const title = "대화 기록";
    const prompt = "**요약** 한 줄";
    const id = await startChat(stack, join(stack.home, "chat-note"), title, prompt);
    await openChat(page, stack, id);
    const answer = log(page).getByRole("article", { name: "Chat Fake" });
    const word = answer.getByText("요약", { exact: true });
    const file = join(stack.home, "notes", `${title}.md`);
    await word.selectText();
    await send(page, word);
    expect(await field(page).inputValue()).toMatch(/\n\n요약$/);
    await dialog(page).getByRole("button", { name: "닫기" }).click();
    await answer.hover();
    await answer.getByRole("button", { name: "노트로 보내기" }).click();
    await expect(field(page)).not.toHaveValue("");
    const preview = await field(page).inputValue();
    expect(preview).toContain(`[${title}](devbox:task/${id})`);
    expect(preview.endsWith(`\n\necho: ${prompt}`)).toBe(true);
    expect(existsSync(file)).toBe(false);
    const confirmed = `${preview}\n\n다시 확인`;
    await field(page).fill(confirmed);
    await dialog(page).getByRole("button", { name: "넣기" }).click();
    await expect(page.getByText(`‘${title}.md’에 넣었습니다.`)).toBeVisible();
    expect(times(readFileSync(file, "utf8"), confirmed)).toBe(1);
  });
});

test("the lines picked in a log go into the note that was chosen, once, and link to their run", async ({
  page,
  stack,
  context,
}) => {
  const notes = join(stack.home, "notes");
  for (const folder of ["운영", "templates"]) mkdirSync(join(notes, folder), { recursive: true });
  writeFileSync(join(notes, "templates/장애 기록.md"), "## 무슨 일이 있었나\n");
  writeFileSync(join(notes, "운영/점검.md"), "# 점검\n");
  const projectId = await stack.gammaProjectId();
  await stack.rpc("runtime.define", {
    projectId,
    saveTo: "thisPc",
    def: {
      kind: "task",
      id: "flaky",
      command: `{ ${LINES.map((line) => `echo '${line}'`).join("; ")}; } >&2; exit 1`,
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
    },
  });
  const run = await stack.rpc("runtime.start", { projectId, id: "flaky", worktree: null });
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.goto(`/runs?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom&runId=${run.id}`);
  const log = pane(page, `run:${run.id}`).getByRole("log", { name: "로그 줄" });
  const line = (text: string) => log.getByText(text, { exact: true });
  await expect(line(LINES[3])).toBeVisible();

  // Three clicks end the selection behind the line, in the columns of the next one.
  await line(LINES[1]).click({ clickCount: 3 });
  await send(page, line(LINES[1]));
  await expect(field(page)).toHaveValue(
    new RegExp(`^출처: \\[flaky 실행\\]\\(devbox:run/${run.id}\\) · [\\d :-]+\\n\\n\`\`\`text\\n${LINES[1]}\\n\`\`\`$`),
  );
  await dialog(page).getByRole("button", { name: "닫기" }).click();
  await expect(dialog(page)).toBeHidden();
  // The same on the last line, behind which the list ends.
  await line(LINES[3]).click({ clickCount: 3 });
  await send(page, line(LINES[3]));
  await expect(field(page)).toHaveValue(new RegExp(`\\n${LINES[3]}\\n\`\`\`$`));
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();

  await drag(page, line(LINES[1]), line(LINES[2]));
  await send(page, line(LINES[2]));
  const shown = await field(page).inputValue();
  const stamped = (text: string) => new RegExp(`^\\d{4}-\\d\\d-\\d\\d [\\d:]{8} UTC stderr ${text}$`, "m");
  for (const text of [LINES[1], LINES[2]]) expect(shown).toMatch(stamped(text));
  await dialog(page).getByRole("combobox", { name: "폴더" }).selectOption("운영");
  await dialog(page).getByRole("radio", { name: "장애 기록" }).check();
  // Previews come and go under the syllables of the title.
  const ime = new Ime(page, await context.newCDPSession(page));
  await dialog(page).getByRole("textbox", { name: "제목" }).press("Control+a");
  await ime.type("디스크 장애");
  await expect(dialog(page).getByRole("textbox", { name: "제목" })).toHaveValue("디스크 장애");
  await field(page).press("Control+Home");
  await ime.type("다시 볼 것");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(field(page)).toHaveValue(`다시 볼 것\n\n${shown}`);
  await expect(dialog(page).getByRole("status")).toHaveText(
    "‘운영/디스크 장애.md’를 만들어 넣습니다. 템플릿의 글 아래에 들어갑니다.",
  );
  const again = await stack.rpc("runtime.start", { projectId, id: "flaky", worktree: null });
  expect(again.id).not.toBe(run.id);
  await dialog(page).getByRole("button", { name: "넣기" }).click();
  await expect(page.getByText("‘운영/디스크 장애.md’에 넣었습니다.")).toBeVisible();
  const file = join(notes, "운영/디스크 장애.md");
  const first = readFileSync(file, "utf8");
  expect(first).toContain(`다시 볼 것\n\n${shown}`);
  for (const text of ["## 무슨 일이 있었나", LINES[1], LINES[2]]) expect(times(first, text), text).toBe(1);

  await page.getByRole("button", { name: "노트 열기" }).click();
  const note = page.locator('[data-workbench] [data-pane-target*="디스크 장애.md"]');
  await expect(note.getByRole("textbox", { name: "노트 편집기" })).toBeVisible({ timeout: 15_000 });
  await note.getByRole("group", { name: "노트 보기" }).getByRole("button", { name: "읽기", exact: true }).click();
  await note.getByRole("region", { name: "읽기" }).getByRole("link", { name: "flaky 실행" }).click();
  await expect(line(LINES[0])).toBeVisible();

  // Two others go to the same note, which another program changes while the window is open.
  await line(LINES[0]).click();
  await drag(page, line(LINES[2]), line(LINES[3]));
  await send(page, line(LINES[3]));
  await dialog(page).getByRole("radio", { name: "있는 노트" }).check();
  await dialog(page)
    .getByRole("button", { name: / 운영$/ })
    .click();
  await expect(dialog(page).getByRole("status")).toHaveText("‘운영/디스크 장애.md’의 맨 끝에 넣습니다.");
  const insert = dialog(page).getByRole("button", { name: "넣기" });
  await expect(insert).toBeEnabled();
  appendFileSync(file, "\n밖에서 고친 줄\n");
  await insert.click();
  await expect(dialog(page).getByRole("alert")).toContainText("넣을 노트가 그사이 바뀌었습니다.");
  expect(readFileSync(file, "utf8")).toBe(`${first}\n밖에서 고친 줄\n`);
  await insert.click();
  await expect(dialog(page)).toBeHidden();
  const second = readFileSync(file, "utf8");
  expect(second.startsWith(`${first}\n밖에서 고친 줄\n`)).toBe(true);
  const added = second.slice(first.length);
  for (const text of ["밖에서 고친 줄", LINES[2], LINES[3]]) expect(times(added, text), text).toBe(1);
});

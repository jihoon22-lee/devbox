/** Another view chosen while a word is composed waits for the word. */
import type { NoteMode } from "../src/features/notes/noteViews";
import { type EditorPage, expect, test } from "./editor-page";

const NAMES: Record<NoteMode, string> = { edit: "편집", source: "원문", read: "읽기" };
const button = ({ page }: EditorPage, mode: NoteMode) => page.getByRole("button", { name: NAMES[mode], exact: true });
const reading = ({ page }: EditorPage) => page.getByRole("region", { name: "읽기" });
/** Without the press that would end the composition: as the palette does it. */
const choose = (editor: EditorPage, mode: NoteMode) =>
  button(editor, mode).evaluate((node) => (node as HTMLButtonElement).click());
/** Whether the editor is without what the edit view adds. */
const plain = ({ page }: EditorPage) =>
  page.evaluate(() => (window as unknown as { noteEditor: { emptied(): boolean } }).noteEditor.emptied());

const NOTE = "# 제목\n\n둘째 \n\n셋째";
const DONE = "# 제목\n\n둘째 하나\n\n셋째";
/** The same in the edit view, with the cursor in the middle. */
const EDITED = DONE.replace("# ", "");

async function composed(editor: EditorPage) {
  await editor.open(NOTE, { views: true });
  await editor.page.locator(".cm-line", { hasText: "둘째" }).click();
  await editor.page.keyboard.press("End");
  await editor.ime.type("하나", { finish: false });
}

test("the source takes the place of the edit view after the word", async ({ editor }) => {
  await composed(editor);
  await choose(editor, "source");
  await expect(button(editor, "source")).toHaveAttribute("aria-pressed", "true");
  await editor.page.waitForTimeout(300);
  expect(await plain(editor)).toBe(false);
  expect(await editor.read()).toMatchObject({ text: DONE, shown: EDITED, starts: 2, ends: 1 });
  await editor.ime.commit();
  await expect.poll(() => plain(editor)).toBe(true);
  expect(await editor.read()).toMatchObject({ text: DONE, shown: DONE, starts: 2, ends: 2, failed: 0 });
  expect(await editor.undoAll()).toBe(NOTE);
});

test("the reading view covers the editor after the word", async ({ editor }) => {
  await composed(editor);
  await choose(editor, "read");
  await expect(button(editor, "read")).toHaveAttribute("aria-pressed", "true");
  await editor.page.waitForTimeout(300);
  await expect(reading(editor)).toHaveCount(0);
  expect(await editor.read()).toMatchObject({ text: DONE, shown: EDITED, starts: 2, ends: 1 });
  await editor.ime.commit();
  await expect(reading(editor)).toContainText("둘째 하나");
  await expect(editor.page.locator(".cm-editor")).toBeHidden();
  await choose(editor, "edit");
  await expect(reading(editor)).toHaveCount(0);
  expect(await editor.read()).toMatchObject({ text: DONE, shown: EDITED });
});

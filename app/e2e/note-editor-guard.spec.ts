/** An extension that throws in the middle of typing leaves the text, the screen and the save right. */
import { type EditorPage, expect, test } from "./editor-page";

const typed = "둘째 하나 둘 abc";

async function typeThrough({ page, ime }: EditorPage) {
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await ime.type("하나 둘");
  await page.keyboard.type(" abc");
}

async function check(editor: EditorPage, rest: string) {
  const whole = typed + rest;
  // The autosave runs a second after the last change.
  await expect.poll(async () => (await editor.read()).saved).toBe(whole);
  const seen = await editor.read();
  expect(seen.text).toBe(whole);
  expect(seen.shown.split("\n")[0]).toBe(typed);
  if (!rest) expect(seen.shown).toBe(typed);
  expect(seen.starts).toBeGreaterThan(0);
  expect(seen.ends).toBe(seen.starts);
  expect(seen.failed).toBe(1);
  expect(
    await editor.page.evaluate(() =>
      (window as unknown as { noteEditor: { emptied(): boolean } }).noteEditor.emptied(),
    ),
  ).toBe(true);
  expect(await editor.undoAll()).toBe(`둘째 ${rest}`);
}

for (const layer of [
  "field",
  "textField",
  "pluginUpdate",
  "decorations",
  "toDOM",
  "updateDOM",
  "listener",
  "filter",
  "key",
  "pluginBlock",
]) {
  test(`keeps text and saving right when ${layer} throws`, async ({ editor }) => {
    await editor.open("둘째 ", { layer });
    await typeThrough(editor);
    await check(editor, "");
  });
}

test("keeps text and saving right when a block scrolled into view throws", async ({ editor }) => {
  const rest = `\n${"줄\n".repeat(400)}끝`;
  await editor.open(`둘째 ${rest}`, { layer: "scrolled" });
  const { page, ime } = editor;
  await page.locator(".cm-line").first().click();
  await page.keyboard.press("End");
  await ime.type("하나", { finish: false });
  expect((await editor.read()).failed).toBe(0);
  // Scrolled by the page, not by a key, so the composition goes on.
  await page.locator(".cm-scroller").evaluate((scroller) => scroller.scrollTo(0, scroller.scrollHeight));
  await expect.poll(async () => (await editor.read()).failed).toBe(1);
  await page.locator(".cm-scroller").evaluate((scroller) => scroller.scrollTo(0, 0));
  await ime.type(" 둘");
  await page.keyboard.type(" abc");
  await check(editor, rest);
});

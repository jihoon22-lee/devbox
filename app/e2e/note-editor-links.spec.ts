/** Links are opened from the edit view: by the bubble, and by a press on one. */
import { call, type EditorPage, expect, test } from "./editor-page";

const press = (editor: EditorPage, key: string) => editor.page.keyboard.press(key);
const frames = ({ page }: EditorPage) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
/** The line the cursor is on. */
const line = async (editor: EditorPage) =>
  (await call(editor, "marked")).split("\n").find((text) => text.includes("¦"));

test("a link opens from its bubble, and a press with Ctrl on it leaves the cursor", async ({ editor }) => {
  const { page, ime } = editor;
  const followed = () => call(editor, "followed");
  const web = { kind: "web", href: "https://e.com/a" };
  const wiki = { kind: "wiki", target: "노트" };
  await editor.open("");
  const note = "앞 [이름](https://e.com/a) 뒤\n\n[[노트]] 끝";
  await call(editor, "put", note.replace("이름", "이¦름"));
  const bubble = page.locator(".cm-note-bubble");
  const open = bubble.getByRole("button", { name: "열기" });
  await expect(bubble).toContainText("https://e.com/a");
  const link = await page.locator(".cm-note-link").first().boundingBox();
  const box = await bubble.boundingBox();
  expect(box?.y).toBeGreaterThanOrEqual((link?.y ?? 0) + (link?.height ?? 0) - 1);
  expect(Math.abs((box?.x ?? 0) - (link?.x ?? 0))).toBeLessThan(3);

  await open.click();
  expect(await followed()).toEqual([web]);
  // The editor still has the keys.
  await press(editor, "ArrowRight");
  expect(await line(editor)).toBe("앞 [이름¦](https://e.com/a) 뒤");
  await press(editor, "Tab");
  await expect(open).toBeFocused();
  await press(editor, "Enter");
  expect(await followed()).toEqual([web]);
  await press(editor, "Escape");
  await expect(page.locator(".cm-content")).toBeFocused();

  await press(editor, "Shift+ArrowLeft");
  await expect(bubble).toHaveCount(0);
  await press(editor, "ArrowRight");
  await expect(bubble).toBeVisible();
  await ime.type("한글", { finish: false });
  await expect(bubble).toHaveCount(0);
  await ime.commit();
  await expect(bubble).toBeVisible();
  await editor.undoAll();

  await call(editor, "put", `${note}¦`);
  // The text does not say where this one leads: the first press shows it.
  const name = async () => {
    const { left, middle } = await call(editor, "letter", note.indexOf("름"));
    await page.keyboard.down("Control");
    await page.mouse.click(left + 2, middle);
    await page.keyboard.up("Control");
    await frames(editor);
  };
  await name();
  expect(await followed()).toEqual([]);
  expect(await line(editor)).toBe("앞 [이¦름](https://e.com/a) 뒤");
  await expect(bubble).toContainText("https://e.com/a");
  await name();
  expect(await followed()).toEqual([web]);

  await call(editor, "put", `${note}¦`);
  const at = await call(editor, "letter", note.indexOf("트]]"));
  await page.keyboard.down("Control");
  await page.mouse.click(at.left + 2, at.middle);
  expect(await followed()).toEqual([wiki]);
  await page.mouse.move(at.left + 2, at.middle);
  await page.mouse.down();
  await page.mouse.move(at.left + 200, at.middle);
  await page.mouse.up();
  await page.keyboard.up("Control");
  await page.mouse.click(at.left + 200, at.middle);
  await page.mouse.click(at.left + 2, at.middle);
  await frames(editor);
  expect(await followed()).toEqual([]);
  expect((await editor.read()).text).toBe(note);
});

test("nothing opens that the bubble has not shown", async ({ editor }) => {
  const { page } = editor;
  const followed = () => call(editor, "followed");
  await editor.open("");
  await call(editor, "put", "[[회의¦록]] 끝\n\n[회의록]: https://e.com/b");
  const bubble = page.locator(".cm-note-bubble");
  const open = bubble.getByRole("button", { name: "열기" });
  await expect(bubble).toContainText("회의록");
  await open.click();
  expect(await followed()).toEqual([]);
  await expect(bubble).toContainText("https://e.com/b");
  // Nor does the second press of a double click open it.
  await open.hover();
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  expect(await followed()).toEqual([]);
  await press(editor, "Tab");
  await press(editor, "Enter");
  expect(await followed()).toEqual([{ kind: "web", href: "https://e.com/b" }]);
  await press(editor, "Escape");

  // With the keys alone, and the new button has them. Out of the link the bubble has shown nothing.
  await call(editor, "put", "¦");
  await call(editor, "put", "[[회의¦록]] 끝\n\n[회의록]: https://e.com/b");
  await press(editor, "Tab");
  await press(editor, "Enter");
  expect(await followed()).toEqual([]);
  await expect(bubble).toContainText("https://e.com/b");
  await expect(open).toBeFocused();
  await press(editor, "Enter");
  expect(await followed()).toEqual([{ kind: "web", href: "https://e.com/b" }]);
});

test("in a note that is only read a press alone shows a link and the next one opens it, and a drag selects", async ({
  editor,
}) => {
  const { page } = editor;
  const note = "앞 [이름이 긴 링크](https://e.com/a) 뒤";
  await editor.open(note, { readOnly: true });
  const at = await call(editor, "letter", note.indexOf("긴"));
  await page.mouse.click(at.left + 2, at.middle);
  await frames(editor);
  expect(await call(editor, "followed")).toEqual([]);
  await expect(page.locator(".cm-note-bubble")).toContainText("https://e.com/a");
  const again = await call(editor, "letter", note.indexOf("긴"));
  await page.mouse.click(again.left + 2, again.middle);
  await frames(editor);
  expect(await call(editor, "followed")).toEqual([{ kind: "web", href: "https://e.com/a" }]);
  await page.mouse.click(5, at.middle);
  const from = await call(editor, "letter", note.indexOf("이름"));
  const to = await call(editor, "letter", note.indexOf("링크"));
  await page.mouse.move(from.left + 1, from.middle);
  await page.mouse.down();
  await page.mouse.move(to.left - 5, to.middle, { steps: 4 });
  await page.mouse.up();
  await frames(editor);
  expect(await call(editor, "marked")).toMatch(/¦.+¦/);
  expect(await call(editor, "followed")).toEqual([]);
});

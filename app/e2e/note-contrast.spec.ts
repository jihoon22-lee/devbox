/** The text of a note is readable in each theme, and has the same size where it is written and where it is read. */

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { decodeFrame, jsonFrame } from "../src/rpc/frame";
import { Ime } from "./ime";
import { each, pixelsOf, type Rgba } from "./pixels";
import { expect, test } from "./support";
import {
  at,
  backdrop,
  contrast,
  expectReadable,
  expectVisibleMark,
  look,
  over,
  parse,
  showTheme,
  THEMES,
} from "./themes";

/** A callout for each of the five colours. */
const TONES = ["note", "tip", "warning", "danger", "quote"];
const NOTE = `---
tags: [하나, 둘]
---
글

# 첫째
## 둘째
### 셋째
#### 넷째
##### 다섯째
###### 여섯째

| 머리 | 둘 |
| --- | --- |
| 첫째 칸 | 값 |

| 한 칸 |
| --- |
| 긴 | 행 |

앞 **굵은** \`한 줄\` [이름](https://example.com/a) 뒤

> 인용한 글

- 점
1. 번호
- [ ] 할 일
- [x] 끝난 일

\`\`\`js
const text = "글"; // 설명
\`\`\`

~~~mermaid
pie
~~~

~~~devbox-db
{"version":1,"id":"ops","fields":[{"key":"day","name":"날짜","type":"date"},{"key":"num","name":"수","type":"number"},{"key":"state","type":"status","name":"상태","options":[{"value":"doing","name":"진행 중"},{"value":"done","name":"완료"}]}],"views":[{"id":"all","name":"전체","type":"table","columns":["day","num"],"filters":[],"sort":[]},{"id":"board","name":"보드","type":"board","groupBy":"state","columns":[],"filters":[],"sort":[]}]}
~~~

---

${TONES.map((word) => `> [!${word}]+ 제목 ${word}\n> 본문 ${word}\n`).join("\n")}
끝
`;
const SIZES = ["24px", "20px", "16px", "14px", "14px", "14px"];

/** The box is the browser's own: only its pixels tell its colours. */
async function expectVisibleBox(page: Page, box: Locator, label: string) {
  // Reading resumes near the editor cursor. A database below the tasks can
  // leave a checkbox clipped by the scroll container when we sample the page.
  await box.evaluate((node) => node.scrollIntoView({ block: "center", behavior: "instant" }));
  const fill = backdrop((await look(box.locator(".."))).layers);
  const seen = each(await pixelsOf(page, box));
  const apart = seen.filter((color) => contrast(color as Rgba, fill) >= 3).length / seen.length;
  expect(apart, `${label}: pixels at 3:1 against what is around it`).toBeGreaterThan(0.12);
}
/** What a pseudo-element paints, over what is behind its element. */
async function painted(element: Locator, pseudo: "::before" | "::after") {
  const fill = backdrop((await look(element)).layers);
  const color = await element.evaluate((node, name) => getComputedStyle(node, name).backgroundColor, pseudo);
  return { fill, color: over(parse(color), fill) };
}
const sizeOf = (element: Locator) => element.evaluate((node) => getComputedStyle(node).fontSize);

for (const theme of THEMES)
  test(`a note is readable in the edit view and the reading view, ${theme.name}`, async ({ page, stack }) => {
    test.slow();
    mkdirSync(join(stack.home, "notes"), { recursive: true });
    writeFileSync(join(stack.home, "notes/contrast.md"), NOTE);
    writeFileSync(
      join(stack.home, "notes/row.md"),
      "---\ntitle: 점검\ndevbox-row: ops/a\nstate: doing\nday: no-date\n---\n",
    );
    await page.setViewportSize({ width: 1100, height: 900 });
    let refuse: (() => void) | undefined;
    const releaseRefusal = () => {
      refuse?.();
      refuse = undefined;
    };
    await page.routeWebSocket(/\/ws\?token=/, (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((message) => {
        if (typeof message !== "string" && message[4] === 0) {
          const body = JSON.parse(new TextDecoder().decode(decodeFrame(message).body));
          if (body.method === "notes.row_update" || body.method === "notes.database_update") {
            refuse = () =>
              socket.send(
                Buffer.from(jsonFrame({ type: "response", id: body.id, error: { code: "notes.open_unsaved" } })),
              );
            return;
          }
        }
        server.send(message);
      });
    });
    await showTheme(page, `${at("/notes", stack.gatewayUrl)}&path=contrast.md`, theme);
    const views = page.getByRole("group", { name: "노트 보기" });
    const editor = page.getByRole("textbox", { name: "노트 편집기" });
    await expect(editor).toHaveAttribute("aria-readonly", "false", { timeout: 15_000 });
    const find = (name: string) => editor.locator(name);
    await expect(find(".cm-note-h1")).toHaveText("첫째");

    for (const [index, size] of SIZES.entries()) {
      const heading = find(`.cm-note-h${index + 1}`);
      expectReadable(await look(heading), `heading ${index + 1}`);
      expect(await sizeOf(heading)).toBe(size);
    }
    const header = find(".cm-note-grid th").first();
    expectReadable(await look(header), "the table header");
    expectReadable(
      await look(find(".cm-note-reason").filter({ hasText: "머리글보다 칸이 많은" })),
      "why a table stays source",
    );
    const td = find(".cm-note-grid td").first();
    const box = td.locator("[role=textbox]");
    const bg = backdrop((await look(td)).layers);
    expectVisibleMark((await look(td)).border, bg, bg, "cell border");
    await box.focus();
    expectVisibleMark(await box.evaluate((node) => getComputedStyle(node).outlineColor), bg, bg, "focused cell");
    await page.keyboard.press("Escape");
    await box.hover();
    const tableButton = find(".cm-note-table-menu");
    await expect(tableButton).toBeVisible();
    expectReadable(await look(tableButton), "the table menu button");
    await tableButton.click();
    const tableMenu = page.getByRole("menu", { name: "표 메뉴" });
    await expect(tableMenu).toBeVisible();
    for (const item of await tableMenu.getByRole("menuitem").all()) expectReadable(await look(item), "a table command");
    await page.keyboard.press("Escape");
    await expect(tableMenu).toBeHidden();
    const properties = find(".cm-note-properties");
    await expect(properties).toHaveText("속성tags [하나, 둘]");
    for (const [name, element] of [
      ["the properties", properties],
      ["their name", properties.locator("span")],
    ] as const)
      expectReadable(await look(element), name);
    const second = find(".cm-note-h2");
    const fold = second.locator(".cm-note-fold");
    for (const state of ["unfolded", "hovered", "folded"]) {
      if (state === "unfolded") await second.hover({ position: { x: 60, y: 24 } });
      else if (state === "hovered") await fold.hover();
      else {
        await fold.click();
        await page.mouse.move(0, 0);
      }
      await expect(fold).toBeVisible();
      const fill = backdrop((await look(fold)).layers);
      const line = await fold.locator("path").evaluate((node) => getComputedStyle(node).stroke);
      expectVisibleMark(line, fill, fill, `the button to fold, ${state}`);
    }
    await fold.click();
    for (const name of ["strong", "code", "link", "bullet"])
      expectReadable(await look(find(`.cm-note-${name}`).first()), name);
    await expect(find(".cm-note-mark").filter({ hasText: "1." })).toHaveCount(1);
    expectReadable(await look(find(".cm-note-mark").filter({ hasText: "1." })), "a number");
    const quote = editor.locator(".cm-line", { hasText: "인용한 글" });
    expectReadable(await look(quote), "a quote");
    const bar = await quote.evaluate((node) => /rgba?\([^)]*\)/.exec(getComputedStyle(node).backgroundImage)?.[0]);
    const page0 = backdrop((await look(quote)).layers);
    expectVisibleMark(bar ?? "", page0, page0, "the line of a quote");
    for (const word of TONES) {
      const title = editor.locator(".cm-line", { hasText: `제목 ${word}` });
      for (const line of [title, editor.locator(".cm-line", { hasText: `본문 ${word}` })])
        expectReadable(await look(line), `a callout, ${word}`);
      const { layers } = await look(title);
      expect(layers[0], `the fill of ${word}`).not.toBe(layers[1]);
      const drawn = await title.evaluate((node) => [
        getComputedStyle(node.querySelector(".cm-note-callout-icon path") as Element).stroke,
        /rgba?\([^)]*\)/.exec(getComputedStyle(node).backgroundImage)?.[0] ?? "",
      ]);
      for (const color of drawn) expectVisibleMark(color, backdrop(layers), page0, `the icon and line of ${word}`);
    }
    const rule = await painted(find(".cm-note-rule"), "::after");
    expect(contrast(rule.color, rule.fill), "a rule").toBeGreaterThanOrEqual(3);
    const boxes = find("input[type=checkbox]");
    await expect(boxes).toHaveCount(2);
    await expectVisibleBox(page, boxes.nth(0), "an open box");
    await expectVisibleBox(page, boxes.nth(1), "a ticked box");
    const code = editor.locator(".cm-line", { hasText: "const text" });
    await code.hover();
    for (const name of ["copy", "reason"]) {
      const element = find(name === "reason" ? ".cm-note-diagram .cm-note-reason" : ".cm-note-" + name);
      await expect(element).toBeVisible();
      expectReadable(await look(element), name);
    }
    const editing = find(".cm-note-database").getByRole("grid");
    await expect(editing).toBeVisible();
    expectReadable(await look(editing.getByRole("columnheader", { name: "제목" })), "database heading while editing");
    expectReadable(
      await look(editing.getByRole("gridcell", { selected: true }).getByRole("button")),
      "selected title while editing",
    );
    const block = (await painted(code, "::before")).color;
    const colours = await code
      .locator("span")
      .evaluateAll((spans) => spans.map((span) => [span.textContent, getComputedStyle(span).color] as const));
    expect(colours.length).toBeGreaterThan(2);
    for (const [text, color] of [["", (await look(code)).color] as const, ...colours])
      expect(contrast(parse(color), block), `code ${text}`).toBeGreaterThanOrEqual(4.5);
    const sizes = [await sizeOf(code), await sizeOf(find(".cm-note-code"))];
    expect(sizes).toEqual(["13px", "13px"]);

    // The marks beside the cursor, and the bubble of the link it is in.
    await editor.getByText("이름").click();
    const bubble = page.locator(".cm-tooltip.cm-note-bubble");
    await expect(bubble).toContainText("https://example.com/a");
    const marks = find(".cm-note-mark").filter({ hasText: "](https" });
    expectReadable(await look(marks), "a mark");
    const frame = await look(bubble);
    expectReadable(await look(bubble.locator("span")), "the target in the bubble");
    expectVisibleMark(frame.border, backdrop(frame.layers), page0, "the frame of the bubble");
    const open = bubble.getByRole("button", { name: "열기" });
    for (const state of ["resting", "hovered"]) {
      if (state === "hovered") await open.hover();
      expectReadable(await look(open), `[열기] ${state}`);
    }

    // The handle of a block, the line where a dragged one goes, and the menu of the block.
    const grip = page.getByTitle("누르면 블록 메뉴, 끌면 옮기기");
    const { x, y } = (await quote.boundingBox()) ?? { x: 0, y: 0 };
    await page.mouse.move(x + 60, y + 10);
    for (const state of ["resting", "hovered"]) {
      if (state === "hovered") await grip.hover();
      const fill = backdrop((await look(grip)).layers);
      const dots = await grip.locator("path").evaluate((node) => getComputedStyle(node).stroke);
      expectVisibleMark(dots, fill, fill, `the handle, ${state}`);
    }
    const plus = page.getByTitle("블록 넣기");
    await plus.hover();
    const under = backdrop((await look(plus)).layers);
    const lines = await plus.locator("path").evaluate((node) => getComputedStyle(node).stroke);
    expectVisibleMark(lines, under, under, "[+], hovered");
    await grip.hover();
    await page.mouse.down();
    await page.mouse.move(x + 60, y - 40, { steps: 4 });
    const drop = page.locator(".cm-note-drop");
    await expect(drop).toBeVisible();
    const { border: dropped, borderWidth } = await look(drop);
    expect(borderWidth).toBe("2px");
    expectVisibleMark(dropped, page0, page0, "the line where a block goes");
    await page.keyboard.press("Escape");
    await page.mouse.up();
    await expect(drop).toBeHidden();

    // Opened from the palette, which had the focus.
    await page.getByRole("button", { name: "명령 팔레트 열기" }).click();
    await page.getByRole("combobox", { name: "명령 검색" }).fill("노트: 블록 메뉴");
    await page.keyboard.press("Enter");
    const menu = page.getByRole("menu", { name: "블록 메뉴" });
    const items = menu.getByRole("menuitem");
    await expect(menu).toBeVisible();
    await expect(menu.locator(":focus, :scope:focus")).toHaveCount(1);
    for (const item of await items.all()) expectReadable(await look(item), `the item ${await item.textContent()}`);
    for (const keys of await menu.locator("kbd").all()) expectReadable(await look(keys), "the keys of an item");
    await items.filter({ hasText: "삭제" }).hover();
    expectReadable(await look(items.filter({ hasText: "삭제" })), "[삭제] hovered");
    await items.filter({ hasText: "유형 바꾸기" }).hover();
    const kind = page.getByRole("menuitem", { name: "제목 1단계" });
    await expect(kind).toBeVisible();
    expectReadable(await look(kind), "a kind of block");
    await page.keyboard.press("Escape");
    await expect(editor).toBeFocused();

    // The list of blocks to put in, also from the palette, and the one behind a slash.
    const blocks = page.getByRole("listbox", { name: "넣을 블록" });
    const readList = async (name: string) => {
      const frame = await look(page.locator(".cm-note-blocks"));
      const fill = backdrop(frame.layers);
      expectVisibleMark(frame.border, fill, page0, `the frame of ${name}`);
      const chosen = blocks.getByRole("option", { selected: true });
      expectReadable(await look(chosen), `what is chosen in ${name}`);
      const outline = await chosen.evaluate((node) => getComputedStyle(node).outlineColor);
      expectVisibleMark(outline, fill, fill, `the mark of it in ${name}`);
      const other = blocks.getByRole("option").nth(2);
      expectReadable(await look(other), `a block in ${name}`);
      await other.hover();
      expectReadable(await look(other), `a block in ${name}, hovered`);
    };
    await page.getByRole("button", { name: "명령 팔레트 열기" }).click();
    await page.getByRole("combobox", { name: "명령 검색" }).fill("노트: 블록 넣기");
    await page.keyboard.press("Enter");
    const search = page.getByRole("combobox", { name: "넣을 블록 찾기" });
    await expect(blocks).toBeVisible();
    await expect(search).toBeFocused();
    await readList("the list of [+]");
    expectReadable(await look(search), "the field of the list");
    await search.fill("없는 말");
    expectReadable(await look(page.getByText("맞는 블록이 없습니다")), "that there is no such block");
    await page.keyboard.press("Escape");
    await expect(editor).toBeFocused();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await page.keyboard.type("/");
    await expect(blocks).toBeVisible();
    await readList("the list of a slash");
    await page.keyboard.press("Escape");
    await expect(blocks).toHaveCount(0);
    for (let undone = 0; undone < 3; undone++) await page.keyboard.press("Control+z");

    await views.getByRole("button", { name: "읽기", exact: true }).click();
    const read = page.getByRole("region", { name: "읽기" });
    await expect(read).toBeVisible({ timeout: 15_000 });
    for (const [index, size] of SIZES.entries()) {
      const heading = read.locator(`h${index + 1}`);
      expectReadable(await look(heading), `heading ${index + 1}, read`);
      expect(await sizeOf(heading)).toBe(size);
    }
    for (const name of ["strong", "p > code", "pre code", "a", "blockquote p", "ol > li"])
      expectReadable(await look(read.locator(name).first()), `${name}, read`);
    expect([await sizeOf(read.locator("pre code").first()), await sizeOf(read.locator("p > code"))]).toEqual(sizes);
    for (const word of TONES) {
      const callout = read.locator("blockquote", { hasText: `제목 ${word}` });
      for (const text of [callout.locator("strong"), callout.locator("p")])
        expectReadable(await look(text), `a callout, ${word}, read`);
      const inside = backdrop((await look(callout)).layers);
      const drawn = await callout.evaluate((node) => [
        getComputedStyle(node).borderLeftColor,
        getComputedStyle(node.querySelector("svg path") as Element).stroke,
        getComputedStyle(node.querySelector("button path") as Element).stroke,
      ]);
      for (const color of drawn) expectVisibleMark(color, inside, page0, `the marks of ${word}, read`);
    }
    const line = await read
      .locator("blockquote")
      .first()
      .evaluate((node) => getComputedStyle(node).borderLeftColor);
    expectVisibleMark(line, page0, page0, "the line of a quote, read");
    const { fill, color } = await read.locator("hr").evaluate((node) => ({
      color: getComputedStyle(node).backgroundColor,
      fill: getComputedStyle(document.body).backgroundColor,
    }));
    expect(contrast(parse(color), parse(fill)), "a rule, read").toBeGreaterThanOrEqual(3);
    const grid = read.getByRole("grid");
    const selected = grid.getByRole("gridcell", { selected: true });
    await expect(selected).toBeVisible();
    expectReadable(await look(grid.getByRole("columnheader", { name: "제목" })), "database heading");
    expectReadable(await look(selected.getByRole("button")), "selected title");
    expectReadable(await look(grid.getByText("확인 필요", { exact: true })), "cell issue");
    const outline = await selected.evaluate((node) => getComputedStyle(node).outlineColor);
    expectVisibleMark(
      outline,
      backdrop((await look(selected)).layers),
      backdrop((await look(grid)).layers),
      "selected cell",
    );
    await expectVisibleBox(page, read.locator("input[type=checkbox]").nth(0), "an open box, read");
    await expectVisibleBox(page, read.locator("input[type=checkbox]").nth(1), "a ticked box, read");
    const create = read.getByRole("button", { name: "새 행", exact: true });
    const attach = read.getByRole("button", { name: "기존 노트 추가…" });
    expectReadable(await look(create), "create row");
    expectReadable(await look(attach), "attach note");
    await create.click();
    const rowDialog = page.getByRole("dialog", { name: "새 행" });
    expectReadable(await look(rowDialog.getByRole("textbox", { name: "제목" })), "row title");
    await rowDialog.getByRole("button", { name: "취소" }).click();
    await grid.getByRole("gridcell").nth(2).dblclick();
    const number = grid.getByRole("textbox");
    await number.fill("12a");
    await number.press("Enter");
    expectReadable(await look(number), "a number being edited");
    expectReadable(await look(grid.getByText("숫자만 적을 수 있습니다. 예: 12, -3.5")), "a number error");
    await number.press("Escape");
    await read.getByRole("button", { name: "전체 메뉴" }).click();
    await page.getByRole("menuitem", { name: "보기 설정…" }).click();
    const settings = page.getByRole("dialog", { name: "보기 설정" });
    const name = settings.getByLabel("이름", { exact: true });
    await expect(name).toHaveValue("전체");
    expectReadable(await look(name), "view name");
    await name.fill("");
    const session = await page.context().newCDPSession(page);
    const ime = new Ime(page, session);
    await ime.type("한글", { finish: false });
    await ime.enter("passes");
    await expect(name).toHaveValue("한글");
    await expect(name).toBeFocused();
    const apply = settings.getByRole("button", { name: "적용" });
    await apply.click();
    await expect(apply).toHaveAttribute("aria-disabled", "true");
    await expect(apply).toBeFocused();
    await expect.poll(() => !!refuse).toBe(true);
    releaseRefusal();
    await expect(settings.getByText(/그 창에서 저장한 뒤/)).toBeVisible();
    await expect(name).toHaveValue("한글");
    await settings.getByRole("button", { name: "취소" }).click();
    await read.getByRole("button", { name: "속성…" }).click();
    const fields = page.getByRole("dialog", { name: "속성", exact: true });
    await fields.getByRole("button", { name: "속성 추가" }).click();
    const fieldName = fields.getByLabel("이름", { exact: true });
    await fieldName.click();
    await ime.type("작업", { finish: false });
    await ime.enter("passes");
    await expect(fieldName).toHaveValue("작업");
    const key = fields.getByLabel("키", { exact: true });
    await expect(key).toHaveValue("작업");
    expectReadable(await look(key), "suggested property key");
    await session.detach();
    await fields.getByRole("button", { name: "취소" }).click();
    await read.getByRole("tab", { name: "보드" }).click();
    const board = read.getByRole("region", { name: "데이터베이스의 보드" });
    const card = board.getByRole("button", { name: "점검" });
    await expect(card).toBeVisible();
    expectReadable(await look(board.getByText("점검", { exact: true })), "a card");
    await card.hover();
    const lane = board.getByRole("group", { name: "완료 0" });
    const target = (await lane.boundingBox())!;
    await page.mouse.down();
    await page.mouse.move(target.x + 36, target.y + 60, { steps: 3 });
    await expect(lane).toHaveAttribute("data-over", "true");
    const mark = await look(lane);
    expectVisibleMark(mark.outline, backdrop(mark.layers), backdrop((await look(board)).layers), "drop column");
    await page.mouse.up();
    const moving = board.getByText("‘완료’로 옮기는 중");
    await expect(moving).toBeVisible();
    await expect(card).toBeFocused();
    expectReadable(await look(moving), "moving");
    await expect.poll(() => !!refuse).toBe(true);
    releaseRefusal();
    const refusal = read.getByText(/그 창에서 저장한 뒤/);
    await expect(refusal).toBeVisible();
    expectReadable(await look(refusal), "kept request");
    await showTheme(page, `${at("/notes", stack.gatewayUrl)}&path=row.md`, theme);
    const propertiesPanel = page.getByRole("region", { name: "행 속성" });
    await expect(propertiesPanel).toBeVisible({ timeout: 15000 });
    expectReadable(await look(propertiesPanel.getByText("상태", { exact: true })), "row property name");
    expectReadable(await look(propertiesPanel.getByRole("button", { name: /상태.*진행 중/ })), "row property value");
  });

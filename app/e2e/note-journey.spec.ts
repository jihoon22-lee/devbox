import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { log } from "./chatScreen";
import { Ime } from "./ime";
import { expect, test } from "./support";

const path = "운영/장애 기록.md";
const original = `---
title: 장애 기록
tags: [운영]
---
# 장애 기록

원인은 연결 수 제한이다.

> [!NOTE]- 진단 기록
> - 연결 200개
> - 대기 37개
`;
const edited = `---
title: 장애 기록
tags: [운영]
---
# 장애 기록
- [ ] 연결 수 늘리기
- [ ] 알림 고치기

| 항목 | 값 |
|---|---|
| 연결 | 200 |
| 대기 | 37 |

> 원인은 연결 수 제한이다.

> [!NOTE]- 진단 기록
> - 연결 200개
> - 대기 37개
`;
const reply = "## 조치\n\n한도를 400으로 올렸습니다.";

test("a page grows from a failure to its answer", async ({ page, stack }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error" && message.text().startsWith("note editor")) errors.push(message.text());
  });
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol !== "data:" && url.hostname !== "127.0.0.1") errors.push(url.origin);
  });
  const file = join(stack.home, "notes", path);
  const hash = () => createHash("sha256").update(readFileSync(file)).digest("hex");
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, original);
  // A new folder may not yet be watched. Start with the file in the index.
  await stack.stopDaemon();
  await stack.startDaemon();
  const event = (type: string, value: object) => ({ event: { type, value } });
  writeFileSync(
    stack.chatScript,
    JSON.stringify([
      {
        on: "instruct",
        do: [
          event("accepted", { instruction: "$id" }),
          event("turnStarted", { turn: "$turn", by: "user", quiet: false }),
          event("item", {
            key: "answer",
            turn: "$turn",
            open: true,
            body: { kind: "answer", text: "", questions: [] },
          }),
          event("append", { key: "answer", text: reply }),
          event("closed", { key: "answer", status: "done" }),
          event("turnEnded", { turn: "$turn", end: { type: "completed" } }),
        ],
      },
    ]),
  );
  await page.addInitScript(() => localStorage.setItem("devbox.lastProfile", "fake"));
  await page.goto(`/notes?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  const ime = new Ime(page, await page.context().newCDPSession(page));
  await page.getByRole("searchbox", { name: "노트 찾기" }).focus();
  await ime.type("장애");
  await page.getByRole("button", { name: "장애 기록 운영", exact: true }).click();

  const note = page.locator(`[data-pane-target*="${path}"]`).getByRole("article");
  const view = (name: string) =>
    note.getByRole("group", { name: "노트 보기" }).getByRole("button", { name, exact: true });
  const editor = note.getByRole("textbox", { name: "노트 편집기" });
  const line = (hasText: string) => editor.locator(".cm-line", { hasText });
  const callout = line("진단 기록").locator(".cm-note-fold");
  await expect(editor).toHaveAttribute("aria-readonly", "false");
  await expect(view("편집")).toHaveAttribute("aria-pressed", "true");
  await expect(line("장애 기록")).not.toContainText("#");
  await expect(editor.locator(".cm-note-properties")).toHaveText("속성title 장애 기록 · tags [운영]");
  await expect(callout).toHaveAttribute("aria-expanded", "false");

  const press = (key: string) => page.keyboard.press(key);
  const enter = async (word: string) => {
    await ime.type(word, { finish: false });
    await ime.enter("after");
  };
  await line("장애 기록").click();
  await press("End");
  await press("Enter");
  await enter("/할");
  await enter("연결 수 늘리기");
  await enter("알림 고치기");
  await press("Enter");
  await enter("/표");
  for (const word of ["항목", "값", "연결", "200", "대기", "37"]) {
    await ime.type(word);
    await press(word === "37" ? "Escape" : "Tab");
  }
  await line("원인은").click();
  await press("ContextMenu");
  await page.getByRole("menuitem", { name: "유형 바꾸기" }).hover();
  await page.getByRole("menuitem", { name: "인용", exact: true }).click();
  await callout.click();
  await expect(line("대기 37개")).toBeVisible();
  await line("진단 기록").hover();
  await callout.click();
  await expect(callout).toHaveAttribute("aria-expanded", "false");
  const saved = note.getByRole("status", { name: "저장 상태" });
  await expect(saved).toContainText("저장됨");
  expect(readFileSync(file)).toEqual(Buffer.from(edited));

  const tasks = async () => (await stack.rpc("agents.list", { includeClosedHours: 24 })).items;
  await line("연결 수 늘리기").click({ clickCount: 3 });
  await note.getByRole("button", { name: "에이전트 작업 만들기" }).click();
  const start = page.getByRole("dialog", { name: "새 에이전트 작업" });
  await expect(start.getByLabel("지시문", { exact: true })).toHaveValue("- [ ] 연결 수 늘리기\n");
  expect(await tasks()).toEqual([]);
  await start.getByRole("radio", { name: "독립 폴더", exact: true }).check();
  await start.getByRole("combobox", { name: "도구", exact: true }).click();
  await page.getByRole("option", { name: "Chat Fake", exact: true }).click();
  await expect(start.getByRole("radio", { name: "대화", exact: true })).toBeChecked();
  await start.getByRole("button", { name: "시작", exact: true, disabled: false }).click();

  const answer = log(page).getByRole("article", { name: "Chat Fake" });
  await expect(answer).toContainText("한도를 400으로 올렸습니다.");
  const items = await tasks();
  expect(items).toHaveLength(1);
  const id = items[0]!.id;
  await answer.hover();
  await answer.getByRole("button", { name: "노트로 보내기", disabled: false }).click();
  const dialog = page.getByRole("dialog", { name: "노트로 보내기" });
  await dialog.getByRole("radio", { name: "있는 노트" }).check();
  await dialog.getByRole("button", { name: "장애 기록 운영", exact: true }).click();
  await expect(dialog.getByRole("status")).toHaveText("‘운영/장애 기록.md’의 맨 끝에 넣습니다.");
  const preview = await dialog.getByRole("textbox", { name: "넣을 글" }).inputValue();
  expect(preview.split("\n")[0]).toContain(`](devbox:task/${id})`);
  expect(preview).toMatch(/^출처: .+\n\n## 조치\n\n한도를 400으로 올렸습니다\.$/);
  await dialog.getByRole("button", { name: "넣기", disabled: false }).click();
  await page.getByRole("button", { name: "노트 열기" }).click();
  const inserted = readFileSync(file, "utf8");
  const marker = inserted.split("\n").find((line) => line.startsWith("<!-- devbox:insert:"));
  expect(marker).toMatch(/^<!-- devbox:insert:.+ -->$/);
  expect(inserted).toBe(`${edited}\n${marker}\n${preview}\n`);

  await view("읽기").click();
  const reading = note.getByRole("region", { name: "읽기" });
  await note.getByRole("navigation", { name: "목차" }).getByRole("button", { name: "조치" }).click();
  await expect(reading.getByRole("heading", { name: "조치" })).toBeInViewport();
  await reading.getByRole("checkbox", { name: "연결 수 늘리기" }).click();
  await expect.poll(() => readFileSync(file, "utf8")).toBe(inserted.replace("[ ]", "[x]"));
  const before = hash();
  await reading.getByRole("link").click();
  await expect(page.locator(`[data-pane-target="agent:${id}"]`).getByRole("log", { name: "대화" })).toBeVisible();
  expect(await tasks()).toHaveLength(1);

  const tab = page.getByRole("tab", { name: /장애 기록/ });
  await tab.click();
  await expect(reading).toBeVisible();
  await page.reload();
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await expect(view("읽기")).toHaveAttribute("aria-pressed", "true");
  await expect(reading.getByRole("checkbox", { name: "연결 수 늘리기" })).toBeChecked();
  await view("편집").click();
  await expect(editor).toHaveAttribute("aria-readonly", "false");
  expect(hash()).toBe(before);
  expect(errors).toEqual([]);
});

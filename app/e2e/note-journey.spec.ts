import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import type { Page } from "@playwright/test";
import { decodeFrame } from "../src/rpc/frame";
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
  test.slow();
  await page.setViewportSize({ width: 1680, height: 940 });
  const changes: string[] = [];
  const delayed: (() => void)[] = [];
  let pause = false;
  await page.routeWebSocket(/\/ws\?token=/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      if (typeof message !== "string" && message[4] === 0) {
        const { method } = JSON.parse(new TextDecoder().decode(decodeFrame(message).body));
        if (
          typeof method === "string" &&
          /^notes\.(?:row_update|database_update|row_create|row_attach|database_create)$/.test(method)
        )
          changes.push(method);
      }
      server.send(message);
    });
    server.onMessage((message) => {
      if (pause && typeof message !== "string" && message[4] === 0) {
        const event = JSON.parse(new TextDecoder().decode(decodeFrame(message).body));
        if (event.type === "event" && event.payload?.databases) {
          delayed.push(() => socket.send(message));
          return;
        }
      }
      socket.send(message);
    });
  });
  const errors: string[] = [];
  function monitor(page: Page) {
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => {
      if (message.type() === "error" && message.text().startsWith("note editor")) errors.push(message.text());
    });
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (url.protocol !== "data:" && url.hostname !== "127.0.0.1") errors.push(url.origin);
    });
  }
  monitor(page);
  const file = join(stack.home, "notes", path);
  const hash = () => createHash("sha256").update(readFileSync(file)).digest("hex");
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, original);
  writeFileSync(join(dirname(file), "당직.md"), "# 당직\n\n[[장애 기록]]\n");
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
  // The first match is in the title property. Leaving it for the heading folds the properties again.
  await expect(line("title: 장애 기록")).toBeVisible();
  const heading = editor.locator(".cm-note-h1");
  await expect(heading).toHaveText("장애 기록");
  await heading.click();
  await expect(editor.locator(".cm-note-properties")).toHaveText("속성title 장애 기록 · tags [운영]");
  await expect(callout).toHaveAttribute("aria-expanded", "false");

  const press = (key: string) => page.keyboard.press(key);
  const enter = async (word: string) => {
    await ime.type(word, { finish: false });
    await ime.enter("after");
  };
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

  const dbPath = "운영/운영 점검.md";
  const dbFile = join(stack.home, "notes", dbPath);
  const db = page.locator(`[data-pane-target*="${dbPath}"]`);
  const fileText = () => readFileSync(file, "utf8");
  const linked = fileText();
  const contents = (text: string) => text.slice(text.indexOf("\n---\n") + 5);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const box = (name: string) => page.getByRole("textbox", { name, exact: true });
  const pick = async (label: string, name: string) => {
    await page.getByRole("combobox", { name: label, exact: true }).click();
    await page.getByRole("option", { name, exact: true }).click();
  };
  const grid = db.getByRole("grid");
  const row = grid.getByRole("row").filter({ hasText: "장애 기록" });
  const column = (n: number) => row.getByRole("gridcell").nth(n);
  const changeView = async (target: Page, name: string) => {
    const choice = target.getByRole("tablist", { name: "보기", exact: true }).getByRole("tab", { name, exact: true });
    await choice.click();
    await expect(choice).toHaveAttribute("aria-selected", "true");
  };
  const board = (target: Page) => target.getByRole("region", { name: "데이터베이스의 보드" });
  const card = (target: Page) => board(target).getByRole("button", { name: "장애 기록", exact: true });
  const inColumn = (target: Page, name: string) =>
    board(target)
      .getByRole("group", { name: name + " 1", exact: true })
      .getByRole("button", { name: "장애 기록", exact: true });
  const move = async (target: Page, to: string) => {
    await card(target).focus();
    await target.keyboard.press("ContextMenu");
    await target.getByRole("menuitem", { name: "다른 열로 이동…" }).click();
    const choices = target.getByRole("listbox");
    await expect(choices).toBeFocused();
    for (let i = 0; i < 4; i++) {
      if ((await choices.locator("[data-active]").innerText()).includes(to)) break;
      await target.keyboard.press("ArrowDown");
    }
    await expect(choices.locator("[data-active]")).toContainText(to);
    await target.keyboard.press("Enter");
  };
  await test.step("운영 폴더에서 운영 점검 만들기", async () => {
    await page.getByRole("searchbox", { name: "노트 찾기" }).fill("");
    await button("운영 메뉴").click();
    await page.getByRole("menuitem", { name: "새 데이터베이스…" }).click();
    await expect(page.getByRole("combobox", { name: "폴더" })).toHaveValue("운영");
    await box("이름").focus();
    await ime.type("운영 점검");
    await box("ID").fill("ops");
    await button("만들기").click();
    await expect(db.getByText("행이 없습니다.", { exact: true })).toBeVisible();
    const definition = readFileSync(resolve("../crates/notes/tests/fixtures/default-definition.txt"), "utf8");
    expect(readFileSync(dbFile, "utf8")).toBe(
      "---\ntitle: 운영 점검\n---\n# 운영 점검\n\n```devbox-db\n" + definition + "```\n",
    );
  });
  await test.step("기한을 더하고 장애 기록을 붙인 뒤 새 행 만들기", async () => {
    await button("속성…").click();
    await button("속성 추가").click();
    await box("이름").focus();
    await ime.type("기한");
    await pick("형", "날짜");
    await expect(box("키")).toHaveValue("기한");
    await box("키").fill("due");
    await button("적용").click();
    await expect(page.getByRole("dialog", { name: "속성" })).toHaveCount(0);
    await button("기존 노트 추가…").click();
    const attach = page.getByRole("dialog", { name: "기존 노트 추가" });
    await attach.getByRole("textbox").focus();
    await ime.type("장애 기록");
    await attach.getByRole("button", { name: /운영\/장애 기록\.md/ }).click();
    await attach.getByRole("button", { name: "추가", exact: true }).click();
    await expect(row).toBeVisible();
    expect(fileText()).toBe(linked.replace("\n---\n", "\ndevbox-row: ops/장애-기록\n---\n"));
    await column(1).dblclick();
    await page.getByRole("option", { name: /진행 중/ }).click();
    await expect.poll(fileText).toContain("status: doing\n");
    await column(2).dblclick();
    const date = column(2).getByRole("textbox");
    await date.fill("2026-12-30");
    await date.press("Enter");
    await expect.poll(fileText).toContain("due: 2026-12-30\n");
    await button("새 행").click();
    await box("제목").focus();
    await ime.type("점검표 정리");
    await button("만들기").click();
    await expect(grid.getByRole("button", { name: "점검표 정리" })).toBeVisible();
  });
  await test.step("진행 중인 행만 보이는 표 추가", async () => {
    await button("보기 추가").click();
    await page.getByRole("menuitem", { name: "표", exact: true }).click();
    await box("이름").fill("");
    await ime.type("진행 중");
    await button("필터 추가").click();
    await pick("필터 1 속성", "상태");
    await pick("필터 1 조건", "같음");
    await pick("필터 1 값", "진행 중");
    await button("적용").click();
    await expect(db.getByRole("tab", { name: "진행 중", exact: true })).toHaveAttribute("aria-selected", "true");
    await expect(grid).toHaveAttribute("aria-rowcount", "2");
    await expect(row).toBeVisible();
  });
  await test.step("보드에서 한 번 끌면 상태 한 줄만 바뀐다", async () => {
    await changeView(page, "상태별");
    await expect(inColumn(page, "진행 중")).toBeVisible();
    const start = fileText();
    changes.length = 0;
    await card(page).hover();
    await page.mouse.down();
    const end = (await board(page).getByText("완료", { exact: true }).boundingBox())!;
    await page.mouse.move(end.x + 10, end.y + 8, { steps: 6 });
    await page.mouse.up();
    await expect(inColumn(page, "완료")).toBeFocused();
    expect(fileText()).toBe(start.replace("status: doing\n", "status: done\n"));
    expect(changes).toEqual(["notes.row_update"]);
    await changeView(page, "전체");
    await expect(column(1)).toContainText("완료");
    await changeView(page, "진행 중");
    await expect(db).toContainText("필터에 맞는 행이 없습니다.");
  });

  await test.step("두 창에서 같은 카드에 다른 값을 보낸 뒤 확인하고 바꾸기", async () => {
    await changeView(page, "상태별");
    await move(page, "진행 중");
    await expect(inColumn(page, "진행 중")).toBeFocused();
    const otherPage = await page.context().browser()!.newPage();
    monitor(otherPage);
    try {
      await stack.bindContext(otherPage.context());
      const url = new URL("/notes", page.url());
      url.searchParams.set("gateway", stack.gatewayUrl);
      url.searchParams.set("path", dbPath);
      url.searchParams.set("renderer", "dom");
      await otherPage.goto(url.href);
      await changeView(otherPage, "상태별");
      await expect(inColumn(otherPage, "진행 중")).toBeVisible();
      pause = true;
      await move(otherPage, "할 일");
      await expect(inColumn(otherPage, "할 일")).toBeFocused();
      await expect.poll(() => delayed.length).toBeGreaterThan(0);
      await page.bringToFront();
      await expect(inColumn(page, "진행 중")).toBeVisible();
      await move(page, "완료");
      await expect(db).toContainText("다른 곳에서 ‘할 일’로 바뀌었습니다.");
      expect(fileText()).toContain("status: todo\n");
      pause = false;
      for (const send of delayed.splice(0)) send();
      await button("‘완료’으로 바꾸기").click();
      await expect(inColumn(page, "완료")).toBeVisible();
      await expect.poll(fileText).toContain("status: done\n");
    } finally {
      pause = false;
      await otherPage.close();
    }
  });
  await test.step("카드로 연 노트에서 본문과 기한을 함께 저장", async () => {
    await card(page).click();
    const panel = note.getByRole("region", { name: "행 속성" });
    await expect(panel).toBeVisible();
    expect(contents(fileText())).toBe(contents(linked));
    const backlinks = note.getByRole("button", { name: "백링크", exact: true });
    if ((await backlinks.getAttribute("aria-pressed")) === "false") await backlinks.click();
    await expect(
      note.getByRole("complementary", { name: "백링크" }).getByRole("button", { name: /당직/ }),
    ).toBeVisible();
    await view("편집").click();
    await editor.focus();
    await press("Control+End");
    await ime.type("후속 점검");
    await panel.getByRole("button", { name: /기한.*2026-12-30/ }).click();
    const date = panel.getByRole("textbox", { name: "기한" });
    await date.fill("2026-12-31");
    await date.press("Enter");
    await expect.poll(fileText).toContain("due: 2026-12-31\n");
    expect(contents(fileText())).toBe(contents(linked) + "후속 점검");
  });
  await test.step("다른 편집기의 변경이 1초 안에 표에 보인다", async () => {
    await page.getByRole("tab", { name: /운영 점검/ }).click();
    await changeView(page, "전체");
    const cell = grid.getByRole("row").filter({ hasText: "점검표 정리" }).getByRole("gridcell").nth(1);
    await expect(cell).toBeVisible();
    const otherFile = join(dirname(file), "점검표 정리.md");
    const old = readFileSync(otherFile, "utf8");
    const now = old.replace("\n---\n", '\nstatus: "doing" # 밖에서 변경\n---\n');
    expect(now).not.toBe(old);
    const seen = await cell.evaluateHandle((node) => {
      const result = { at: 0 };
      const observer = new MutationObserver(() => {
        if (node.textContent?.includes("진행 중")) {
          result.at = Date.now();
          observer.disconnect();
        }
      });
      observer.observe(node, { subtree: true, childList: true, characterData: true });
      return result;
    });
    const at = Date.now();
    writeFileSync(otherFile, now);
    await expect(cell).toContainText("진행 중");
    const elapsed = (await seen.evaluate((result) => result.at)) - at;
    expect(elapsed).toBeGreaterThanOrEqual(0);
    expect.soft(elapsed).toBeLessThanOrEqual(1000);
    expect(readFileSync(otherFile, "utf8")).toBe(now);
  });
  await test.step("새로 고친 뒤 보기와 값 확인", async () => {
    await page.reload();
    await expect(db.getByRole("tablist", { name: "보기", exact: true }).getByRole("tab")).toHaveText([
      "전체",
      "상태별",
      "진행 중",
    ]);
    await changeView(page, "전체");
    await expect(column(1)).toContainText("완료");
    await expect(column(2)).toContainText("2026-12-31");
    await changeView(page, "진행 중");
    await expect(grid.getByRole("button", { name: "점검표 정리" })).toBeVisible();
    await expect(row).toHaveCount(0);
    expect(errors).toEqual([]);
  });
});

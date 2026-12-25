import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { chooseScope, composerText, expect, type Stack, test } from "./support";

test.use({ runtimeEnabled: true });

const WEB = { id: "0123456789ab", name: "app-web-1", composeProject: "app", ports: "0.0.0.0:8080->80/tcp" };

const list = (page: Page) => page.getByRole("complementary", { name: "목록" });
const logLines = (page: Page) => page.getByRole("log", { name: "로그 줄" });

async function openRuns(page: Page, stack: Stack) {
  await page.setViewportSize({ width: 1440, height: 980 });
  await page.goto(`/runs?gateway=${encodeURIComponent(stack.gatewayUrl)}`);
  await expect(page.getByText("데몬 연결됨", { exact: true })).toBeVisible();
}

async function register(stack: Stack, name: string) {
  return (await stack.rpc("projects.add", { path: join(stack.home, "projects", name) })).id;
}

async function defineTask(stack: Stack, projectId: string, id: string, command: string) {
  await stack.rpc("runtime.define", {
    projectId,
    saveTo: "thisPc",
    def: {
      kind: "task",
      id,
      command,
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
    },
  });
}

test("with no project registered, a port leads to the log of its container", async ({ page, stack }) => {
  stack.containers([WEB]);
  stack.containerLog(WEB.id, "owned container line");
  await openRuns(page, stack);
  expect((await stack.rpc("projects.list", {})).items).toEqual([]);
  await expect(list(page).getByText(WEB.name, { exact: true })).toBeVisible();
  await list(page).getByRole("button", { name: "시스템 상태", exact: true }).click();
  // A listener of this PC on the same port names the container too.
  await page
    .getByRole("button", { name: `포트 8080 · ${WEB.name} 컨테이너 열기` })
    .first()
    .click();
  // Written before the pane opened.
  await expect(logLines(page).getByText("owned container line", { exact: true })).toBeVisible();
  expect(stack.calls("docker")).toContain("logs --timestamps --follow --tail 200 " + WEB.id.padEnd(64, "0"));
});

test("a broken project file hides only that project's rows until it is fixed", async ({ page, stack }) => {
  await stack.gammaProjectId();
  await register(stack, "alpha");
  const file = (name: string, text: string) => {
    mkdirSync(join(stack.home, "projects", name, ".devbox"), { recursive: true });
    writeFileSync(join(stack.home, "projects", name, ".devbox/devbox.toml"), text);
  };
  const service = (id: string) => `[[service]]\nid='${id}'\ncommand='true'\n`;
  file("gamma", service("gamma-web"));
  file("alpha", "[[service]\n");
  await openRuns(page, stack);
  await expect(list(page).getByRole("button", { name: "gamma-web 시작", exact: true })).toBeVisible();
  await expect(list(page).getByText("읽지 못한 프로젝트 1곳")).toBeVisible();
  await expect(list(page).getByText("alpha: .devbox/devbox.toml을 읽을 수 없습니다.")).toBeVisible();
  file("alpha", service("alpha-web"));
  await expect(list(page).getByRole("button", { name: "alpha-web 시작", exact: true })).toBeVisible();
  await expect(list(page).getByText("읽지 못한 프로젝트 1곳")).toHaveCount(0);
  await expect(list(page).getByRole("button", { name: "gamma-web 시작", exact: true })).toBeVisible();
});

test("an open run keeps its log and search while the scope of the list changes", async ({ page, stack }) => {
  const gamma = await stack.gammaProjectId();
  await register(stack, "alpha");
  await defineTask(stack, gamma, "scoped", "printf 'scoped line %s\\n' 1 2 3");
  await openRuns(page, stack);
  await list(page).getByRole("button", { name: "scoped 시작", exact: true }).click();
  const view = page.getByRole("region", { name: "실행 로그" });
  await expect(logLines(page).getByText("scoped line 3", { exact: true })).toBeVisible();
  // The three lines behind the one that says an attempt began.
  await expect(view).toContainText("따라가는 중 · 4줄");
  const search = view.getByLabel("로그 검색");
  await search.fill("scoped line 2");
  const pane = page.locator('[data-pane-target^="run:"][data-active]');
  const heading = await pane.getByRole("heading").first().innerText();
  // A view that was made again would lose the mark.
  await view.evaluate((element) => element.setAttribute("data-e2e-mounted", "before"));
  for (const scope of ["전체", "alpha", "미연결"]) {
    await chooseScope(page, scope);
    await expect(pane.getByRole("heading").first()).toHaveText(heading);
    await expect(view).toHaveAttribute("data-e2e-mounted", "before");
    await expect(view).toContainText("따라가는 중 · 4줄");
    await expect(search).toHaveValue("scoped line 2");
  }
});

test("a long run is filtered, searched and quoted while its lines pour in", async ({ page, stack }) => {
  test.slow();
  const gamma = await stack.gammaProjectId();
  await defineTask(stack, gamma, "other", "true");
  await defineTask(
    stack,
    gamma,
    "bulk",
    "seq -f 'bulk %06g' 1 100000; while [ ! -e more ]; do sleep 0.1; done; echo after-bulk",
  );
  stack.containers([WEB]);
  stack.containerLog(WEB.id, "web ready");
  await openRuns(page, stack);
  await list(page).getByRole("button", { name: "bulk 시작", exact: true }).click();

  const view = page.getByRole("region", { name: "실행 로그" });
  await view.getByRole("button", { name: "소스 추가" }).click();
  await view.getByLabel("소스 종류").selectOption("container");
  await view.getByLabel("컨테이너 선택").selectOption(WEB.id);
  await view.getByRole("button", { name: "추가", exact: true }).click();
  await list(page).getByLabel("실행 찾기").fill("bulk");
  await expect(list(page).getByRole("button", { name: "other 시작", exact: true })).toHaveCount(0);
  await expect(list(page).getByRole("button", { name: "bulk 중지", exact: true })).toBeVisible();
  await list(page).getByRole("button", { name: "필터 지우기" }).click();
  await expect(list(page).getByRole("button", { name: "other 시작", exact: true })).toBeVisible();

  const log = logLines(page);
  const line = (text: string) => log.getByText(text, { exact: true });
  // 100,000 lines take longer than one expectation: the wait has the whole (slow) test.
  await line("bulk 100000").waitFor();
  const search = view.getByLabel("로그 검색");
  await search.fill("bulk 060000");
  await view.getByRole("button", { name: "지난 로그 검색" }).click();
  await expect(view.getByText("검색 결과 1줄")).toBeVisible();
  await expect(line("bulk 060000")).toBeVisible();
  await view.getByRole("button", { name: "실시간 로그" }).click();

  await line("bulk 099998").click();
  await line("bulk 100000").click({ modifiers: ["Shift"] });
  const picked = log.locator("[data-picked]");
  await expect(picked).toHaveCount(3);
  writeFileSync(join(stack.home, "projects/gamma/more"), "");
  stack.containerLog(WEB.id, "web after");
  await expect(line("after-bulk")).toBeVisible();
  await expect(line("web after")).toBeVisible();
  await expect(picked).toHaveText([/bulk 099998$/, /bulk 099999$/, /bulk 100000$/]);

  await view.getByRole("button", { name: "대화에 인용" }).click();
  const quote = page.getByRole("dialog", { name: "대화에 인용" }).getByTestId("quote-text");
  await expect(quote).toContainText("bulk 100000");
  const quoted = (await quote.innerText())
    .split("\n")
    .filter((text) => text.startsWith("> "))
    .map((text) => text.replace(/^> .*? stdout /, ""));
  expect(quoted).toEqual(["bulk 099998", "bulk 099999", "bulk 100000"]);
});

// A stored secret cannot be made here: its key is sealed by Windows alone. That a stored value is masked
// in a quote: `a_value_a_program_escaped_is_masked_in_lines_and_titles` in crates/daemon/src/quote_tests.rs.
test.describe("quoting a file log", () => {
  // A conversation's host would start in a scope, which the fixture's private XDG_RUNTIME_DIR cannot reach
  // the user manager for. Nothing is run here.
  test.use({ runtimeEnabled: false });

  test("a token written in two colours is masked in the quote, and nothing is sent", async ({ page, stack }) => {
    // Made of pieces, so that no scanner takes this file for a leak.
    const [head, tail] = [["ghp", "devboxfix"].join("_"), "ture0123456789"];
    await stack.gammaProjectId();
    const file = join(stack.home, "projects/gamma/quote.log");
    writeFileSync(file, "");
    stack.containers([WEB]);
    stack.containerLog(WEB.id, "web ready");
    await stack.rpc("agents.start", {
      requestId: "e2e-quote",
      target: { kind: "managed", projectId: null },
      title: "quote target",
      profile: "chat",
      prompt: "first",
      mode: "chat",
    });
    // What the tool was told. Its first instruction shows that the count below counts.
    const told = () => {
      const received = `${stack.chatScript}.received.jsonl`;
      const lines = existsSync(received) ? readFileSync(received, "utf8").split("\n").slice(0, -1) : [];
      return lines.filter((text) => ["instruct", "steer"].includes(JSON.parse(text).command?.type)).length;
    };
    await expect.poll(told).toBe(1);

    await openRuns(page, stack);
    await list(page)
      .getByRole("button", { name: `${WEB.name} 로그` })
      .click();
    const view = page.getByRole("region", { name: "실행 로그" });
    const line = (text: string) => logLines(page).getByText(text, { exact: true });
    await view.getByRole("button", { name: "소스 추가" }).click();
    await view.getByLabel("소스 종류").selectOption("file");
    await view.getByLabel("소스 경로 또는 ID").fill(file);
    await view.getByRole("button", { name: "추가", exact: true }).click();
    // The container's line is of the new read, which follows the file from its end: what comes now is shown.
    await expect(view.getByRole("button", { name: `file:${file} 소스 제거` })).toBeVisible();
    await line("web ready").waitFor();
    appendFileSync(file, `before the token\ntoken \u001b[31m${head}\u001b[32m${tail}\u001b[0m\nafter the token\n`);

    await line("before the token").click();
    await line("after the token").click({ modifiers: ["Shift"] });
    await expect(logLines(page).locator("[data-picked]")).toHaveCount(3);
    await view.getByRole("button", { name: "대화에 인용" }).click();
    const dialog = page.getByRole("dialog", { name: "대화에 인용" });
    const preview = dialog.getByTestId("quote-text");
    await expect(preview).toContainText("after the token");
    await expect(dialog).toContainText("줄 3개 · 가린 곳 1개");
    const quoted = (await preview.textContent()) as string;
    for (const part of [head, tail]) expect(quoted).not.toContain(part);
    await dialog.getByRole("button", { name: "초안에 붙이기" }).click();
    await page.getByRole("button", { name: "열기", exact: true }).click();
    await expect.poll(() => composerText(page)).toBe(quoted);
    expect(told()).toBe(1);
  });
});

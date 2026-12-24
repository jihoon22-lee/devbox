import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { join, relative } from "node:path";
import type { Page } from "@playwright/test";
import packageJson from "../package.json" with { type: "json" };
import { expect, type Stack, test } from "./support";

async function open(page: Page, stack: Stack, path: string) {
  await page.goto(`${path}?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
}

const SECRET = "outside-the-folder";

/**
 * A repository in which reading carelessly runs commands: each leaves a marker file named after it.
 * The daemon's own tests add a partial clone, a submodule and an old Git.
 */
function plantedRepository(stack: Stack) {
  const repo = join(stack.home, "planted");
  const marks = join(stack.home, "marks");
  const bin = join(stack.home, "planted-bin");
  for (const dir of [repo, marks, bin, join(stack.home, "outside")]) mkdirSync(dir);
  writeFileSync(join(stack.home, "outside/secret.txt"), `${SECRET}\n`);
  const git = (...args: string[]) =>
    execFileSync("git", ["-C", repo, ...args], { env: stack.env, stdio: "pipe", timeout: 5000 });
  const script = (name: string, body: string) => {
    const file = join(bin, name);
    writeFileSync(file, `#!/bin/sh\n: > '${join(marks, name)}'\n${body}\n`, { mode: 0o700 });
    return file;
  };
  git("init", "-q", "-b", "main");
  const tracked = ["a.txt", "local.flt", "global.glob", "conv.tc"];
  for (const name of tracked) writeFileSync(join(repo, name), "one\n");
  writeFileSync(join(repo, ".gitattributes"), "*.flt filter=local\n*.glob filter=global\n*.tc diff=tc\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  git("config", "core.fsmonitor", script("fsmonitor", "exit 1"));
  git("config", "diff.external", script("external-diff", "exit 0"));
  git("config", "diff.tc.textconv", script("textconv", 'cat "$1"'));
  git("config", "filter.local.clean", script("local-filter", "cat"));
  appendFileSync(join(stack.home, ".gitconfig"), `[filter "global"]\n\tclean = ${script("global-filter", "cat")}\n`);
  writeFileSync(join(repo, ".git/hooks/post-index-change"), `#!/bin/sh\n: > '${join(marks, "hook")}'\n`, {
    mode: 0o700,
  });
  for (const name of tracked) writeFileSync(join(repo, name), "two\n");
  writeFileSync(join(repo, "new.txt"), "new\n");
  symlinkSync("../outside/secret.txt", join(repo, "file-link"));
  symlinkSync("../outside", join(repo, "folder-link"));
  /** The markers left since the last call. */
  const fired = () =>
    readdirSync(marks)
      .map((name) => {
        rmSync(join(marks, name));
        return name;
      })
      .sort();
  return { repo, tracked, fired };
}

/** Every file below `.git` with what it holds; times may change. */
function contents(root: string, dir = root): Record<string, string> {
  return Object.fromEntries(
    readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) return Object.entries(contents(root, path));
      return [[relative(root, path), createHash("sha256").update(readFileSync(path)).digest("hex")]];
    }),
  );
}

test("an unregistered repository is read without running it", async ({ page, stack }) => {
  test.slow();
  const { repo, tracked, fired } = plantedRepository(stack);
  // The control: ordinary Git commands on a copy do run what was planted.
  const copy = join(stack.home, "planted-copy");
  cpSync(repo, copy, { recursive: true, verbatimSymlinks: true });
  // A newer time than the index holds makes Git read the files again.
  const later = new Date(Date.now() + 5000);
  for (const name of tracked) utimesSync(join(copy, name), later, later);
  for (const args of [["status"], ["diff"], ["diff", "--no-ext-diff"]])
    execFileSync("git", ["-C", copy, ...args], { env: stack.env, stdio: "pipe", timeout: 5000 });
  expect(fired()).toEqual(["external-diff", "fsmonitor", "global-filter", "hook", "local-filter", "textconv"]);

  const before = contents(join(repo, ".git"));
  await open(page, stack, "/terminal");
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  const pane = page.locator("[data-workbench] [data-terminal-session]");
  // Drawn first: before that there is no status to wait out, and keys typed while attaching are dropped.
  await expect(pane.locator(".xterm-rows")).toBeVisible();
  await expect(pane.getByRole("status")).toHaveCount(0);
  await expect(pane.locator(".xterm-helper-textarea")).toBeFocused();
  await page.keyboard.type("cd planted && touch ../shell-moved\n");
  await expect.poll(() => existsSync(join(stack.home, "shell-moved"))).toBe(true);
  const session = (await pane.getAttribute("data-terminal-session")) as string;

  await page
    .locator(`[data-terminal-list-session="${session}"]`)
    .getByRole("button", { name: / 메뉴$/ })
    .click();
  await page.getByRole("menuitem", { name: "이 폴더 보기", exact: true }).click();
  const view = page.locator(`[data-pane-target="folder:session:${session}"]`);
  const files = view.getByRole("list", { name: "폴더의 파일" });
  await expect(files.getByRole("listitem").filter({ hasText: "file-link" })).toContainText("링크");
  await expect(files.getByRole("listitem").filter({ hasText: "folder-link" })).toContainText("링크");
  await expect(files.getByRole("button", { name: /link/ })).toHaveCount(0);
  for (const name of [...tracked, "new.txt"]) {
    await files.getByRole("button", { name, exact: true }).click();
    await expect(view.locator(".cm-content")).toContainText(name === "new.txt" ? "new" : "two");
  }
  await view.getByRole("tab", { name: "변경", exact: true }).click();
  const changed = view.getByRole("list", { name: "바뀐 파일" });
  for (const name of tracked) {
    await changed.getByRole("button", { name: new RegExp(`^${name.replace(".", "\\.")}`) }).click();
    await expect(view.getByRole("region", { name: "변경 검토" })).toContainText("two");
  }
  for (const name of ["new.txt", "file-link", "folder-link"]) {
    await changed.getByRole("button", { name: new RegExp(`^${name.replace(".", "\\.")}`) }).click();
    // A link is named as a new file and only said to be a link.
    if (name === "new.txt") await expect(view.locator(".cm-content")).toContainText("new");
    else await expect(view).toContainText("링크입니다.");
    await expect(view).not.toContainText(SECRET);
  }
  expect(fired()).toEqual([]);
  expect(contents(join(repo, ".git"))).toEqual(before);

  // The app's own channel, asking for writes with the ID of this view.
  const refused = await page.evaluate(
    async ({ gatewayUrl, instance, version, session }) => {
      const load = (path: string) => import(/* @vite-ignore */ path);
      const [{ RpcClient }, { wsTransport }] = await Promise.all([
        load("/src/rpc/client.ts"),
        load("/src/rpc/transport-ws.ts"),
      ]);
      const client = new RpcClient(wsTransport(gatewayUrl), { version, instance, client: "dev" });
      await new Promise<void>((resolve) => {
        client.onState((state: string) => state === "ready" && resolve());
        client.start();
      });
      const { id } = await client.call("folders.open", { session });
      const root = `project:${id}`;
      const rev = { hash: "0".repeat(64), size: 4, mtimeNs: "0", ino: "0" };
      const call = async (method: string, params: unknown) => {
        try {
          await client.call(method, params, { clientRequestId: crypto.randomUUID() });
          return "accepted";
        } catch (error) {
          return (error as { code: string }).code;
        }
      };
      const answers = {
        claim: await call("documents.claim", {
          key: { root, path: "a.txt" },
          policy: { kind: "code" },
          windowId: "e2e",
        }),
        save: await call("documents.save", { leaseId: id, seq: 1, baseRev: rev, expect: "present", text: "written\n" }),
        delete: await call("files.delete", { key: { root, path: "a.txt" }, expect: rev }),
        stage: await call("git.stage", { target: { projectId: id }, path: "a.txt", expect: { fingerprint: "0" } }),
      };
      client.stop();
      return answers;
    },
    { gatewayUrl: stack.gatewayUrl, instance: stack.instance, version: packageJson.version, session },
  );
  expect(refused).toEqual({
    claim: "documents.out_of_scope",
    save: "documents.lease_lost",
    delete: "files.out_of_scope",
    stage: "git.invalid_target",
  });
  expect(readFileSync(join(repo, "a.txt"), "utf8")).toBe("two\n");
  expect(fired()).toEqual([]);
  expect(contents(join(repo, ".git"))).toEqual(before);
});

test("a dedicated folder becomes a project", async ({ page, stack }) => {
  test.slow();
  const started = await stack.rpc("agents.start", {
    requestId: "e2e-dedicated",
    target: { kind: "managed", projectId: null },
    title: null,
    profile: "fake",
    prompt: "Write the report",
  });
  const id = started.id;
  await expect.poll(async () => (await stack.rpc("agents.get", { id })).state).toBe("waiting");
  const kept = await stack.rpc("agents.get", { id });
  const folder = kept.workdir;
  expect(realpathSync(join(folder, ".."))).toBe(realpathSync(join(stack.home, `devbox-${stack.instance}-work`)));
  writeFileSync(join(folder, "report.txt"), "first draft\n");

  await open(page, stack, `/agents`);
  // The first screen beside the list offers the same task.
  await page
    .getByRole("complementary", { name: "목록" })
    .getByRole("button")
    .filter({ has: page.getByText("Write the report", { exact: true }) })
    .click();
  await page.getByRole("article", { name: "에이전트 작업 상세" }).getByRole("button", { name: "더 보기" }).click();
  await page.getByRole("menuitem", { name: "프로젝트로 등록", exact: true }).click();
  const name = folder.split("/").at(-1) as string;
  await expect(page.getByText(`프로젝트로 등록했습니다: ${name}`)).toBeVisible();

  await page.keyboard.press("Control+Shift+O");
  const switcher = page.getByRole("dialog", { name: "프로젝트", exact: true });
  await switcher.getByRole("combobox", { name: "프로젝트 검색" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(switcher).toBeHidden();
  await page.keyboard.press("Control+4");
  await page.getByRole("button", { name: "report.txt", exact: true }).click();
  const editor = page.getByRole("textbox", { name: "코드 편집기" });
  await expect(editor).toContainText("first draft");
  await editor.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("dedicatedmarker");
  await page.keyboard.press("Control+S");
  await expect.poll(() => readFileSync(join(folder, "report.txt"), "utf8")).toContain("dedicatedmarker");

  await page.keyboard.press("Control+Shift+F");
  await page.getByRole("textbox", { name: "검색어" }).fill("dedicatedmarker");
  // The open file's tab and its row in the list have the name too; only a hit goes on with the project.
  const hit = page.getByRole("button", { name: `report.txt ${name}` });
  await expect(async () => {
    await page.getByRole("button", { name: "검색", exact: true }).click();
    await expect(hit).toBeVisible({ timeout: 2000 });
  }).toPass({ timeout: 20_000 });

  const after = await stack.rpc("agents.get", { id });
  expect([after.location, after.projectId, after.workdir]).toEqual([kept.location, kept.projectId, kept.workdir]);
  expect([after.location, after.projectId]).toEqual(["managed", null]);
});

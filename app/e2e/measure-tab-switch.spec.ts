import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { dirname, join } from "node:path";
import type { Page } from "@playwright/test";
import { bigNote, PICTURE } from "./big-note";
import { databaseVault, recordSets } from "./database-vault";
import {
  attachJson,
  livePane,
  outputShown,
  percentile,
  RUNS,
  SETS,
  sampleSets,
  startChat,
  useWords,
  WAIT_MS,
  WARMUP,
} from "./measure";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");
test.use({ runtimeEnabled: true });

const TARGETS = ["shell", "agent", "note", "log", "chat", "blocks", "database"] as const;
type Name = (typeof TARGETS)[number] | "anchor";

/** What tells that a target is drawn: `text` is in sight inside `lines` (or `root` itself). */
interface Shown {
  root: string;
  lines?: string;
  text: string;
  /** A terminal is not drawn while its overlay says it is attaching. */
  terminal?: boolean;
  editable?: boolean;
  /** A box that has to take text as well. */
  composer?: string;
}
type Times = { drawn: number; focused?: number };

declare global {
  interface Window {
    targetPressedAt: number;
  }
}

const section = (page: Page, label: string) =>
  page.getByRole("navigation", { name: "섹션" }).getByRole("button", { name: label, exact: true });

/**
 * For a target with no tab: the section in the activity bar, then the terminal tab or the task's row. Returns the
 * last press.
 */
async function lastPressOnSections(page: Page, name: Name) {
  if (name === "note" || name === "blocks" || name === "database") return section(page, "노트");
  if (name === "log") return section(page, "실행");
  if (name === "chat") {
    await section(page, "에이전트").click();
    const list = page.getByRole("complementary", { name: "목록" });
    return list.getByRole("button").filter({ has: page.getByText("Chat tab", { exact: true }) });
  }
  if (name === "agent") {
    await section(page, "에이전트").click();
    const list = page.getByRole("complementary", { name: "목록" });
    return list.getByRole("button").filter({ has: page.getByText("Waiting one", { exact: true }) });
  }
  if (new URL(page.url()).pathname !== "/terminal") await section(page, "터미널").click();
  // The anchor's tab was opened first.
  return page
    .locator(":is([data-terminal-page], [data-workbench])")
    .getByRole("tab")
    .nth(name === "anchor" ? 0 : 1);
}

/** With tabs and panes: the target's own tab, by the ID noted while it was on screen. */
const lastPressOnTabRow = (page: Page, tabId: string) =>
  page.locator(`[data-tab-id="${tabId}"][role="tab"], [data-tab-id="${tabId}"] [role="tab"]`);

/** Makes the tab on screen a lasting one, so the next target does not replace it, and returns its ID. */
async function keepTab(page: Page) {
  const tab = page.locator('[data-tab-id][aria-selected="true"], [data-tab-id]:has([aria-selected="true"])');
  await tab.dblclick();
  const id = await tab.getAttribute("data-tab-id");
  if (!id) throw new Error("The active tab has no ID");
  return id;
}

/**
 * Resolves with the time from the next click to the first screen update after the target is drawn, and, when
 * asked, after it also has the keyboard. Start it before the click.
 */
const timesAfterClick = (page: Page, shown: Shown, withFocus: boolean) =>
  page.evaluate(
    ({ shown, withFocus, wait }) =>
      new Promise<Times>((resolve, reject) => {
        window.targetPressedAt = 0;
        const times: Partial<Times> = {};
        const seen = { drawn: false, focused: false };
        const inSight = (root: Element) => {
          const lines = shown.lines ? root.querySelector(shown.lines) : root;
          if (!lines?.textContent?.includes(shown.text)) return false;
          const holds = (element: Element) => element.textContent?.includes(shown.text) ?? false;
          const leaf = [lines, ...lines.querySelectorAll("*")].find(
            (element) => holds(element) && ![...element.children].some(holds),
          );
          if (!leaf) return false;
          const at = leaf.getBoundingClientRect();
          const box = root.getBoundingClientRect();
          return at.height > 0 && at.bottom > Math.max(box.top, 0) && at.top < Math.min(box.bottom, innerHeight);
        };
        const stop = () => {
          observer.disconnect();
          clearTimeout(timer);
          removeEventListener("focusin", check, true);
          removeEventListener("scroll", check, true);
        };
        const record = (key: keyof Times) => {
          seen[key] = true;
          requestAnimationFrame(() => {
            times[key] = performance.now() - window.targetPressedAt;
            if (times.drawn === undefined || (withFocus && times.focused === undefined)) return;
            stop();
            resolve(times as Times);
          });
        };
        const check = () => {
          if (!window.targetPressedAt) return;
          const root = document.querySelector(shown.root);
          if (!root) return;
          if (shown.terminal && root.querySelector('[role="status"]')) return;
          if (shown.editable && root.getAttribute("contenteditable") !== "true") return;
          if (shown.composer && document.querySelector(shown.composer)?.matches(":disabled") !== false) return;
          const wantsFocus = withFocus && !seen.focused && root.contains(document.activeElement);
          if ((seen.drawn && !wantsFocus) || !inSight(root)) return;
          if (!seen.drawn) record("drawn");
          if (wantsFocus) record("focused");
        };
        const observer = new MutationObserver(check);
        const timer = setTimeout(() => {
          stop();
          reject(new Error(`${shown.root} was not ready: drawn ${seen.drawn}, focused ${seen.focused}`));
        }, wait);
        observer.observe(document, { childList: true, characterData: true, attributes: true, subtree: true });
        addEventListener("focusin", check, true);
        addEventListener("scroll", check, true);
      }),
    { shown, withFocus, wait: WAIT_MS },
  );

test("time from the last press to an open target being shown again", async ({ page, stack }, info) => {
  test.setTimeout(40 * 60_000);
  const projectId = await stack.gammaProjectId();

  // 200 KiB in 5,000 lines of 41 bytes.
  const vault = join(stack.home, "notes");
  mkdirSync(vault, { recursive: true });
  const lines = Array.from({ length: 5000 }, (_, line) => `${String(line).padStart(4, "0")} ${"note ".repeat(7)}`);
  lines[0] = "tab-note-first".padEnd(40, " .");
  writeFileSync(join(vault, "big.md"), `${lines.join("\n")}\n`);
  // 256 KiB with many blocks, which an editor that draws them has to draw again on every return.
  writeFileSync(join(vault, "blocks.md"), bigNote(256 * 1024));
  mkdirSync(join(vault, dirname(PICTURE)), { recursive: true });
  writeFileSync(
    join(vault, PICTURE),
    Buffer.from(
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAX+XDSwAAAABJRU5ErkJggg==",
      "base64",
    ),
  );

  await stack.rpc("runtime.define", {
    projectId,
    saveTo: "thisPc",
    def: {
      kind: "task",
      id: "tab-log",
      command: "seq -f 'tab-log-%05g' 1 50000",
      cwd: null,
      env: {},
      target: "linux",
      dependsOn: [],
      worktree: null,
      secrets: [],
    },
  });
  const run = await stack.rpc("runtime.start", { projectId, id: "tab-log", worktree: null });
  await expect
    .poll(async () => (await stack.rpc("runtime.get", { runId: run.id })).run.exit?.code, { timeout: WAIT_MS })
    .toBe(0);
  // With scopes on, as the runtime fixture has them, the fake tool exits before its script runs. The finished run
  // is kept, so the task is made by a daemon set up as the other specs' is.
  await stack.stopDaemon();
  const data = databaseVault(vault, 1000);
  stack.env.DEVBOX_NO_SCOPE = "1";
  await stack.startDaemon();
  await stack.waitingAgent();

  // 1,000 items, and in sight at the end one closed answer of 100 KiB.
  useWords(stack);
  const chatFolder = join(stack.home, "chat-tab");
  const chat = await startChat(stack, chatFolder, "Chat tab", "many: 1000");
  const chatState = async () => (await stack.rpc("agents.get", { id: chat })).state;
  await expect.poll(chatState, { timeout: 5 * 60_000 }).toBe("idle");
  const answer = `${"A line of one closed answer of the measure.\n".repeat(2400)}tab-chat-answer`;
  writeFileSync(join(chatFolder, "big.json"), JSON.stringify({ head: answer, tail: [], every: 0 }));
  const { generation } = await stack.rpc("agents.conversation", { id: chat });
  const content = { type: "text" as const, text: "say: big.json" };
  const how = { type: "send" as const };
  await stack.rpc("agents.submit", { id: chat, requestId: "tab-chat", generation, content, how });
  const said = async () => JSON.stringify(await stack.rpc("agents.timeline", { id: chat }));
  await expect.poll(said, { timeout: WAIT_MS }).toContain("echo: say: big.json");

  await page.addInitScript((id) => {
    localStorage.setItem("devbox.currentProject", JSON.stringify({ state: { id }, version: 0 }));
    window.targetPressedAt = 0;
    addEventListener(
      "click",
      (event) => {
        window.targetPressedAt = event.timeStamp;
      },
      true,
    );
  }, projectId);
  await page.goto(`/terminal?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  const workbench = (await page.locator("[data-workbench]").count()) > 0;
  const tabIds = new Map<Name, string>();
  const shown = {} as Record<Name, Shown>;

  // Open every target once. Everything after this stays in one document.
  const openShell = async (name: "anchor" | "shell", not?: string) => {
    const { session } = await livePane(page, { not });
    const text = `tab-42-${name}`;
    await Promise.all([outputShown(page, session, text), page.keyboard.type(`echo tab-$((40+2))-${name}\n`)]);
    shown[name] = { root: `[data-terminal-session="${session}"]`, lines: ".xterm-rows", text, terminal: true };
    if (workbench) tabIds.set(name, await keepTab(page));
    return session;
  };
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  const anchor = await openShell("anchor");
  await page.keyboard.press("Control+Shift+T");
  await openShell("shell", anchor);

  const present = async (name: Name) => {
    await (await lastPressOnSections(page, name)).click();
  };
  const ready = async (name: Name) => {
    const { root, lines, text } = shown[name];
    await expect(page.locator(lines ? `${root} ${lines}` : root)).toContainText(text, { timeout: WAIT_MS });
    // A kind that is not a pane yet stays on its section's own screen.
    const inBody = () => page.locator(root).evaluate((element) => element.closest("[data-workbench]") !== null);
    if (workbench && (await inBody())) tabIds.set(name, await keepTab(page));
  };

  shown.agent = {
    root: 'article[aria-label="에이전트 작업 상세"] [role="tabpanel"][aria-label="터미널"] [data-keyscope="terminal"]',
    lines: ".xterm-rows",
    text: "tab-switch-agent",
    terminal: true,
  };
  await present("agent");
  const agentTerminal = page.locator(shown.agent.root);
  await expect(agentTerminal.locator(".xterm-rows")).toBeVisible();
  await expect(agentTerminal.getByRole("status")).toHaveCount(0);
  await agentTerminal.click();
  await expect(agentTerminal.locator(".xterm-helper-textarea")).toBeFocused();
  // The fake tool prints nothing. Unsent input stays on the screen and leaves the task waiting.
  await page.keyboard.type(shown.agent.text);
  await ready("agent");

  shown.note = { root: '[aria-label="노트 편집기"]', text: "tab-note-first", editable: true };
  await present("note");
  await page.locator('button[title="big.md"]').click();
  await ready("note");

  shown.log = { root: '[aria-label="로그 줄"]', text: "tab-log-50000" };
  await present("log");
  // Picking the definition is what the section remembers; the tabbed body opens the run from it.
  await page.getByRole("button", { name: "tab-log 로그", exact: true }).click();
  await ready("log");

  const pane = `[data-pane-target="agent:${chat}"]`;
  shown.chat = {
    root: `${pane} [role="log"]`,
    text: "echo: say: big.json",
    composer: `${pane} [aria-label="에이전트에게 보낼 지시"]`,
  };
  await present("chat");
  await ready("chat");

  // Only a screen with tabs: the sections' own path would send this name to the terminal.
  if (workbench) {
    shown.blocks = { root: '[aria-label="노트 편집기"]', text: "큰 노트", editable: true };
    await present("blocks");
    await page.locator('button[title="blocks.md"]').click();
    await ready("blocks");
    shown.database = { root: '[data-database-host] [role="grid"]', text: data.token() };
    await page.evaluate(
      async ([module, path]) => {
        const { openTarget } = (await import(/* @vite-ignore */ module)) as typeof import("../src/workbench/open");
        openTarget({ kind: "document", root: "vault", path });
      },
      ["/src/workbench/open.ts", data.name] as const,
    );
    await expect(page.locator(shown.database.root)).toHaveAttribute("aria-rowcount", "1001", { timeout: 60_000 });
    await ready("database");
  }
  const targetNames = TARGETS.filter((name) => name !== "database" && (workbench || name !== "blocks"));

  const select = async (name: Name) => {
    const tabId = tabIds.get(name);
    if (!tabId) return lastPressOnSections(page, name);
    const tab = lastPressOnTabRow(page, tabId);
    // The tab row is out of sight on a section that has no body; going back is not the measured press.
    if (!(await tab.isVisible())) await section(page, "터미널").click();
    return tab;
  };
  // A task's terminal on its section takes the keyboard only after one more press, so only its tab's focus counts.
  const focuses: Record<(typeof TARGETS)[number], boolean> = {
    shell: true,
    agent: tabIds.has("agent"),
    note: false,
    log: false,
    chat: false,
    blocks: false,
    database: false,
  };
  const measure = async (names: readonly (typeof TARGETS)[number][] = targetNames) => {
    const times = {} as Record<(typeof TARGETS)[number], Times>;
    for (const name of names) {
      await (await select("anchor")).click();
      // The anchor's tab may already be the one on screen, and then pressing it leaves the keyboard on the tab.
      await page.locator(shown.anchor.root).click();
      await livePane(page, { id: anchor });
      const press = await select(name);
      await expect(page.locator(shown[name].root)).toHaveCount(0);
      const [sample] = await Promise.all([timesAfterClick(page, shown[name], focuses[name]), press.click()]);
      if (!(sample.drawn > 0)) throw new Error(`Bad time for ${name}: ${sample.drawn}`);
      times[name] = sample;
    }
    return times;
  };
  // The load and the time of every round, to note beside each set how busy the machine was.
  const rounds: { at: string; before: number; after: number }[] = [];
  const noted = async () => {
    const round = { at: new Date().toISOString(), before: loadavg()[0] as number, after: 0 };
    const times = await measure();
    rounds.push({ ...round, after: loadavg()[0] as number });
    return times;
  };
  // Database rounds are separate so a busy set repeats only this target.
  const database = workbench ? await recordSets(async () => (await measure(["database"])).database.drawn) : undefined;
  if (process.env.DEVBOX_MEASURE_DATABASE) {
    if (!database) throw new Error("The database benchmark requires workbench tabs");
    await attachJson(info, "tab-switch", {
      environment: "WSL Chromium",
      screen: "tabs",
      fixture: data.fixture,
      runsPerSet: RUNS,
      warmup: WARMUP,
      targets: { database: { measured: ["drawn"], targetP95Ms: 100, drawn: database } },
    });
    return;
  }
  const sets = await sampleSets(noted);
  const setLoads = Array.from({ length: SETS }, (_, set) => {
    const own = rounds.slice(WARMUP + set * RUNS, WARMUP + (set + 1) * RUNS);
    return { started: own[0]?.at, load: [own[0]?.before, own.at(-1)?.after] };
  });
  const load = { before: rounds[0]?.before, after: rounds.at(-1)?.after };

  const summarize = (values: number[][]) => {
    const each = values.map((set) => ({ p50: percentile(set, 0.5), p95: percentile(set, 0.95) }));
    return {
      medianP50: percentile(
        each.map((set) => set.p50),
        0.5,
      ),
      medianP95: percentile(
        each.map((set) => set.p95),
        0.5,
      ),
      sets: each,
    };
  };
  const targets = Object.fromEntries(
    targetNames.map((name) => [
      name,
      {
        measured: focuses[name] ? ["drawn", "focused"] : ["drawn"],
        drawn: summarize(sets.map((set) => set.map((sample) => sample[name].drawn))),
        ...(focuses[name] && {
          focused: summarize(sets.map((set) => set.map((sample) => sample[name].focused as number))),
        }),
        samples: sets.map((set) => set.map((sample) => sample[name])),
      },
    ]),
  );
  await attachJson(info, "tab-switch", {
    screen: workbench ? "tabs" : "sections",
    tabs: [...tabIds.keys()],
    runsPerSet: RUNS,
    warmup: WARMUP,
    startedAt: rounds[0]?.at,
    load,
    setLoads,
    ...(database && { fixture: data.fixture }),
    targets: { ...targets, ...(database && { database: { measured: ["drawn"], targetP95Ms: 100, drawn: database } }) },
  });
});

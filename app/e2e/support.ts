import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { randomBytes, randomUUID } from "node:crypto";
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { test as base, expect, type Page } from "@playwright/test";
import packageJson from "../package.json" with { type: "json" };
import { decodeFrame, jsonFrame } from "../src/rpc/frame";
import type { Methods } from "../src/rpc/gen/rpc";
import { parseServerMessage } from "../src/rpc/server-message";
import { measuring, pageInstance, recordOutcome, reservePage } from "./measure-fixtures";
import { agentHosts, ownedSessions, type ProcessIdentity, stopFixtureGroup } from "./pane-shutdown";
import { connectFixtureRpc } from "./rpc";
import { RuntimeResources } from "./runtime-resources";
import { stopOwnedTmux } from "./tmux-cleanup";
import { TmuxDiagnostics } from "./tmux-diagnostics";
import { viteAnnounced } from "./vite-readiness";
import { endpoints, ViteCache } from "./workers";

let measuredInstance: string | undefined;
const { version } = packageJson;

// Actual Claude CLI hook payloads match crates/cli/tests/agents.rs and agents_actions.rs.
const FAKE_AGENT = String.raw`#!/usr/bin/env bash
set -e
session="fake-$DEVBOX_AGENT_ID"
send() { printf '%s' "$1" | "$DEVBOX_BIN" agent event --from claude; }
send "{\"hook_event_name\":\"SessionStart\",\"session_id\":\"$session\"}"
send "{\"hook_event_name\":\"UserPromptSubmit\",\"session_id\":\"$session\"}"
send '{"hook_event_name":"PermissionRequest","tool_name":"Bash"}'
date +%s%N > "$HOME/agent-hook-$DEVBOX_AGENT_ID.ns"
send '{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"needs Bash"}'
read -r answer
printf 'change\n' > agent.txt
git add agent.txt
git commit -qm 'agent change'
send '{"hook_event_name":"PostToolUse","tool_name":"Bash"}'
send '{"hook_event_name":"Stop","last_assistant_message":"done"}'
while read -r answer; do send '{"hook_event_name":"Stop","last_assistant_message":"done"}'; done
`;

const quote = (value: string) => `'${value.replaceAll("'", "'\\''")}'`;

// The paths are written in: a run's command may see the fake `bin` without the fixture HOME.
const fullContainerId = (id: string) => id.padEnd(64, "0");
// ps lists short IDs. inspect resolves them or their names, and logs reads only a full ID.
const fakeDocker = (home: string) => `#!/bin/sh
printf '%s\\n' "$*" >> ${quote(join(home, "docker-calls"))}
if [ "$1" = "ps" ]; then
  [ ! -f ${quote(join(home, "docker-rows"))} ] || cat ${quote(join(home, "docker-rows"))}
  exit 0
fi
if [ "$1" = "inspect" ]; then
  for target do :; done
  while read -r id name full; do
    if [ "$target" = "$id" ] || [ "$target" = "$name" ]; then
      printf '%s\\n' "$full"
      exit 0
    fi
  done < ${quote(join(home, "docker-ids"))}
  exit 1
fi
if [ "$1" = "logs" ]; then
  for id do :; done
  lines=${quote(join(home, "docker-log-"))}$id
  if [ -f "$lines" ]; then
    case " $* " in
      *" --tail "*)
        last=$*
        last=\${last#*--tail }
        exec tail -n "\${last%% *}" -f "$lines" ;;
      *" --follow "*) exec tail -n +1 -f "$lines" ;;
      *) exec cat "$lines" ;;
    esac
  fi
fi
echo "owned fixture: Docker unavailable" >&2
exit 1
`;

/** A running container of the fake Docker. */
export interface FakeContainer {
  id: string;
  name: string;
  composeProject?: string;
  /** As `docker ps` writes them: `0.0.0.0:8080->80/tcp`. */
  ports?: string;
}

// Only the listing of the user's services is answered here, so that no name of this PC's units reaches a
// screen or a trace. Everything else is about units a test made, and goes to the real systemctl.
const fakeSystemctl = (calls: string) => `#!/bin/sh
for arg do
  if [ "$arg" = "--type=service,timer" ]; then
    printf '%s\\n' "$*" >> ${quote(calls)}
    echo '[]'
    exit 0
  fi
done
exec /usr/bin/systemctl "$@"
`;

type FixtureChild = ChildProcess & { sessionOwner?: ProcessIdentity };

const quoted = (path: string) => `'${path.replaceAll("'", "'\\''")}'`;

async function stop(child: FixtureChild) {
  if (!child.pid) return; // spawn failed before a process was created
  if (!child.sessionOwner) {
    child.kill("SIGTERM");
    throw new Error("Cannot establish fixture process ownership; preserving fixture HOME");
  }
  await stopFixtureGroup(child.sessionOwner);
}

export class Stack {
  readonly home = mkdtempSync(join(tmpdir(), "devbox-e2e-"));
  readonly instance = measuredInstance ?? `test-${randomBytes(6).toString("hex")}`;
  readonly token = randomBytes(24).toString("hex");
  /** What the tool of the profile "Chat Fake" does; each start of it reads this file. */
  readonly chatScript = join(this.home, "chat.json");
  /** `CODEX_HOME`, for the tool of the profile "Codex Fake": the user's own is never read. */
  readonly codexHome = join(this.home, "codex");
  /** `CLAUDE_CONFIG_DIR`, for the tool of the profile "Claude Fake", for the same reason. */
  readonly claudeHome = join(this.home, "claude");
  /** The script `opencode` of the profile "OpenCode Fake", and what its fake reads and writes. */
  readonly opencodeHome = join(this.home, "opencode");
  /** The same with `agy`, of the profile "Antigravity Fake". */
  readonly antigravityHome = join(this.home, "antigravity");
  /** The script `pi` of the profile "Pi Fake", which is also its `PI_CODING_AGENT_DIR`. */
  readonly piHome = join(this.home, "pi");
  /** The same with `omp`, of the profile "Omp Fake". */
  readonly ompHome = join(this.home, "omp");
  private readonly web: ReturnType<typeof endpoints>;
  private readonly workerCache?: ViteCache;
  private ownCache?: ViteCache;
  readonly gatewayUrl: string;
  readonly children: FixtureChild[] = [];
  readonly logs = new Map<string, string>();
  readonly env: NodeJS.ProcessEnv;
  daemon?: FixtureChild;
  private closing?: Promise<void>;
  readonly runtime?: RuntimeResources;
  readonly tmux: TmuxDiagnostics;
  constructor(options: { runtime?: boolean; parallelIndex?: number; viteCache?: ViteCache } = {}) {
    this.env = { ...process.env, HOME: this.home, DEVBOX_INSTANCE: this.instance };
    try {
      this.web = endpoints(options.parallelIndex ?? 0);
      this.workerCache = options.viteCache;
      this.gatewayUrl = `ws://${this.web.host}:${this.web.gatewayPort}/ws?token=${this.token}`;
      this.env.DEVBOX_NO_SCOPE = "1";
      // A tool host ends itself when this process is gone.
      this.env.DEVBOX_TEST_OWNER = String(process.pid);
      // An inherited absolute index or object directory would be shared across worker homes.
      for (const key of Object.keys(this.env)) {
        if (key.startsWith("GIT_")) delete this.env[key];
      }
      this.env.GIT_CONFIG_NOSYSTEM = "1";
      this.env.GIT_CONFIG_GLOBAL = join(this.home, ".gitconfig");
      delete this.env.TMUX;
      delete this.env.TMUX_TMPDIR;
      for (const [key, directory] of Object.entries({
        XDG_RUNTIME_DIR: "run",
        XDG_DATA_HOME: "data",
        XDG_STATE_HOME: "state",
        XDG_CONFIG_HOME: "config",
        XDG_CACHE_HOME: "cache",
      })) {
        this.env[key] = join(this.home, directory);
        mkdirSync(this.env[key], { mode: 0o700 });
      }
      const fakeBin = join(this.home, "bin");
      mkdirSync(fakeBin);
      this.tmux = new TmuxDiagnostics(this.home, this.instance, this.env);
      this.tmux.install(fakeBin);
      // Every browser fixture may navigate to Runs; never query the host's Docker or list its user services.
      writeFileSync(join(fakeBin, "docker"), fakeDocker(this.home), { mode: 0o700 });
      writeFileSync(join(fakeBin, "systemctl"), fakeSystemctl(join(this.home, "systemctl-calls")), { mode: 0o700 });
      this.env.PATH = `${fakeBin}:${this.env.PATH ?? "/usr/bin:/bin"}`;
      this.env.CODEX_HOME = this.codexHome;
      mkdirSync(this.codexHome);
      this.env.CLAUDE_CONFIG_DIR = this.claudeHome;
      mkdirSync(this.claudeHome);
      mkdirSync(join(this.home, "projects/alpha/.git"), { recursive: true });
      mkdirSync(join(this.home, "projects/beta"), { recursive: true });
      writeFileSync(
        join(this.home, ".gitconfig"),
        "[user]\n name = devbox-test\n email = test@devbox.invalid\n[init]\n defaultBranch = main\n",
      );
      const repo = join(this.home, "projects/gamma");
      mkdirSync(repo, { recursive: true });
      const git = (...args: string[]) =>
        execFileSync("git", ["-C", repo, ...args], { env: this.env, stdio: "pipe", timeout: 5000 });
      git("init", "-b", "main");
      git("config", "user.name", "devbox-test");
      git("config", "user.email", "test@devbox.invalid");
      writeFileSync(join(repo, "initial.txt"), "initial\n");
      git("add", "initial.txt");
      git("commit", "-qm", "initial");
      const config = join(this.env.XDG_CONFIG_HOME as string, "devbox");
      mkdirSync(join(config, this.instance), { recursive: true });
      writeFileSync(
        join(config, this.instance, "tmux.conf"),
        readFileSync(resolve("../crates/terminal/assets/tmux.conf")),
      );
      const tool = join(this.home, "fake-tool.sh");
      writeFileSync(tool, FAKE_AGENT);
      const command = `bash ${quoted(tool)}`;
      writeFileSync(this.chatScript, "[]");
      // Delegation must be able to confirm the same absolute launcher at every start.
      const synthetic = join(fakeBin, "synthetic");
      const toolScript = quoted(resolve("../crates/harness/fixtures/synthetic/tool.py"));
      writeFileSync(synthetic, `#!/bin/sh\nexec python3 -B ${toolScript} ${quoted(this.chatScript)} "$@"\n`, {
        mode: 0o700,
      });
      const chat = quoted(synthetic);
      const fake = (name: string) => {
        const path = join(fakeBin, name);
        const script = resolve(`../crates/harness/fixtures/${name}/fake-${name}.py`);
        writeFileSync(path, `#!/bin/sh\nexec python3 -I ${quoted(script)} "$@"\n`, { mode: 0o700 });
        return quoted(path);
      };
      const codex = fake("codex");
      const claude = fake("claude");
      const script = (folder: string, program: string, lines: string) => {
        mkdirSync(folder);
        const path = join(fakeBin, program);
        writeFileSync(path, `#!/bin/sh\n${lines} "$@"\n`, { mode: 0o700 });
        return quoted(path);
      };
      const acp = (folder: string, program: string, as: string) => {
        const fake = quoted(resolve("../crates/harness/fixtures/acp/fake-acp.py"));
        return script(folder, program, `exec python3 -B ${fake} --as ${as} --dir ${quoted(folder)}`);
      };
      const opencode = acp(this.opencodeHome, "opencode", "opencode");
      const antigravity = acp(this.antigravityHome, "agy", "antigravity");
      // Both read the same variable: each script sets its own.
      const rpc = (folder: string, program: string) => {
        const fake = quoted(resolve(`../crates/harness/fixtures/${program}/fake-${program}.py`));
        return script(folder, program, `export PI_CODING_AGENT_DIR=${quoted(folder)}\nexec python3 -B ${fake}`);
      };
      const pi = rpc(this.piHome, "pi");
      const omp = rpc(this.ompHome, "omp");
      writeFileSync(
        join(config, "config.toml"),
        `[[agents.profiles]]\nid="fake"\nlabel="Fake"\ncommand=${JSON.stringify(command)}\nhooks="claude"\n` +
          `[[agents.profiles]]\nid="chat"\nlabel="Chat Fake"\ncommand=${JSON.stringify(chat)}\nhooks="synthetic"\n` +
          `[[agents.profiles]]\nid="codex-fake"\nlabel="Codex Fake"\ncommand=${JSON.stringify(codex)}\nhooks="codex"\n` +
          `[[agents.profiles]]\nid="claude-fake"\nlabel="Claude Fake"\ncommand=${JSON.stringify(claude)}\nhooks="claude"\n` +
          `[[agents.profiles]]\nid="antigravity-fake"\nlabel="Antigravity Fake"\ncommand=${JSON.stringify(antigravity)}\nhooks="antigravity"\n` +
          `[[agents.profiles]]\nid="opencode-fake"\nlabel="OpenCode Fake"\ncommand=${JSON.stringify(opencode)}\nhooks="opencode"\n` +
          `[[agents.profiles]]\nid="pi-fake"\nlabel="Pi Fake"\ncommand=${JSON.stringify(pi)}\nhooks="pi"\n` +
          `[[agents.profiles]]\nid="omp-fake"\nlabel="Omp Fake"\ncommand=${JSON.stringify(omp)}\nhooks="omp"\n`,
      );
      if (options.runtime) this.runtime = new RuntimeResources(this.instance, this.env);
    } catch (error) {
      rmSync(this.home, { recursive: true, force: true });
      throw error;
    }
  }
  /** The arguments of each call to a fake so far, one line per call. Of `systemctl`, only the listings. */
  calls(program: "docker" | "systemctl"): string[] {
    try {
      return readFileSync(join(this.home, `${program}-calls`), "utf8")
        .split("\n")
        .filter(Boolean);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
  }
  /** What the fake Docker lists from now on. */
  containers(list: FakeContainer[]) {
    const rows = list.map(({ id, name, composeProject, ports = "" }) =>
      JSON.stringify({
        ID: id,
        Names: name,
        Image: "owned-fixture",
        State: "running",
        Status: "Up",
        Ports: ports,
        Labels: composeProject ? `com.docker.compose.project=${composeProject}` : "",
      }),
    );
    writeFileSync(
      join(this.home, "docker-ids"),
      list.map(({ id, name }) => [id, name, fullContainerId(id)].join(" ") + "\n").join(""),
    );
    writeFileSync(join(this.home, "docker-rows"), rows.map((row) => `${row}\n`).join(""));
  }
  containerLog(id: string, text: string) {
    appendFileSync(join(this.home, `docker-log-${fullContainerId(id)}`), `${new Date().toISOString()} ${text}\n`);
  }
  async withRpc<T>(run: (client: import("../src/rpc/client").RpcClient) => Promise<T>) {
    const client = await connectFixtureRpc(
      join(this.env.XDG_RUNTIME_DIR as string, `devbox-${this.instance}.sock`),
      this.instance,
    );
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await Promise.race([
        run(client),
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => {
            client.stop();
            reject(new Error("Fixture RPC operation timed out"));
          }, 10_000);
        }),
      ]);
    } finally {
      clearTimeout(timer);
      client.stop();
    }
  }
  rpc<M extends keyof Methods>(method: M, params: Methods[M]["params"]) {
    return this.withRpc((client) =>
      client.call(method, params, { clientRequestId: randomUUID(), signal: AbortSignal.timeout(10_000) }),
    );
  }
  /** A main window with the fixture tool selected before the start dialog probes it. */
  async agentsPage(page: Page, view: "list" | "history" = "list") {
    await page.addInitScript(() => localStorage.setItem("devbox.lastProfile", "chat"));
    await page.goto(`/agents?view=${view}&gateway=${encodeURIComponent(this.gatewayUrl)}&renderer=dom`);
    await expect(page.getByText("데몬 연결됨")).toBeVisible();
  }
  async gammaProjectId() {
    const path = join(this.home, "projects/gamma");
    const list = await this.rpc("projects.list", {});
    return list.items.find((project) => project.path === path)?.id ?? (await this.rpc("projects.add", { path })).id;
  }
  async waitingAgent(title = "Waiting one") {
    const projectId = await this.gammaProjectId();
    const task = await this.rpc("agents.create", {
      projectId,
      title,
      profile: "fake",
      baseBranch: null,
      worktree: true,
      prompt: "x",
    });
    await expect
      .poll(async () => (await this.rpc("agents.get", { id: task.id })).state, { timeout: 10_000 })
      .toBe("waiting");
    return task.id;
  }
  start(name: string, command: string, args: string[], env = this.env) {
    const child: FixtureChild = spawn(command, args, { env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
    this.children.push(child);
    child.on("error", (error) => this.logs.set(name, `${error}\n${this.logs.get(name) ?? ""}`));
    if (child.pid) [child.sessionOwner] = ownedSessions([child.pid]);
    for (const stream of [child.stdout, child.stderr]) {
      stream?.setEncoding("utf8");
      stream?.on("data", (data) => this.logs.set(name, `${this.logs.get(name) ?? ""}${data}`.slice(-16_384)));
    }
    return child;
  }
  async ready(probe: () => Promise<unknown>) {
    const deadline = Date.now() + 20_000;
    let failure: unknown;
    while (Date.now() < deadline) {
      if (this.children.some((child) => child.exitCode !== null || child.signalCode !== null || !child.pid))
        throw new Error(`Child exited: ${this.diagnostics()}`);
      try {
        await probe();
        return;
      } catch (error) {
        failure = error;
      }
      await delay(100);
    }
    throw new Error(`Readiness timeout: ${failure}\n${this.diagnostics()}`);
  }
  // Real Hello/Welcome readiness; no socket-file existence or fixed startup sleeps.
  hello(): Promise<string> {
    return new Promise((resolveHello, reject) => {
      const socket = createConnection(join(this.env.XDG_RUNTIME_DIR as string, `devbox-${this.instance}.sock`));
      let buffer = Buffer.alloc(0);
      const timer = setTimeout(() => {
        socket.destroy();
        reject(new Error("Hello timed out"));
      }, 1_000);
      socket.on("error", reject);
      socket.on("close", () => {
        clearTimeout(timer);
        reject(new Error("Closed before Welcome"));
      });
      socket.on("connect", () =>
        socket.write(jsonFrame({ type: "hello", version, protocol: 1, client: "test", instance: this.instance })),
      );
      socket.on("data", (data) => {
        buffer = Buffer.concat([buffer, data]);
        if (buffer.length < 4) return;
        const size = buffer.readUInt32LE(0) + 4;
        if (size > 4096) {
          reject(new Error("Oversized Welcome"));
          socket.destroy();
          return;
        }
        if (buffer.length < size) return;
        try {
          const message = parseServerMessage(decodeFrame(buffer.subarray(0, size)).body);
          if (message.type !== "welcome" || message.protocol !== 1 || message.version !== version)
            throw new Error("Expected compatible Welcome");
          resolveHello(message.daemonId);
        } catch (error) {
          reject(error);
        }
        socket.destroy();
      });
    });
  }
  async startDaemon() {
    this.runtime?.start();
    const binary = process.env.DEVBOX_E2E_BIN;
    if (!binary) throw new Error("global setup did not supply the binary");
    this.daemon = this.start("daemon", binary, ["daemon", "--foreground"]);
    await this.ready(() => this.hello());
  }
  async stopDaemon() {
    const daemon = this.daemon;
    if (!daemon) return;
    await stop(daemon);
    const index = this.children.indexOf(daemon);
    if (index !== -1) this.children.splice(index, 1);
    if (this.daemon === daemon) this.daemon = undefined;
  }
  async launch() {
    await this.startDaemon();
    const binary = process.env.DEVBOX_E2E_BIN as string;
    this.start("gateway", binary, [
      "dev-gateway",
      "--port",
      String(this.web.gatewayPort),
      "--token",
      this.token,
      "--origin",
      this.web.origin,
    ]);
    // Emitted only after our gateway binds. An occupied port cannot satisfy this probe.
    await this.ready(async () => {
      if (!this.logs.get("gateway")?.split(/\r?\n/).includes(`dev-gateway ${this.gatewayUrl}`))
        throw new Error("Gateway has not bound");
    });
    const cache = this.workerCache ?? (this.ownCache ??= new ViteCache());
    this.start(
      "vite",
      process.execPath,
      [
        resolve("node_modules/vite/bin/vite.js"),
        ...(measuring ? ["preview"] : []),
        "--config",
        "e2e/vite.config.ts",
        "--host",
        this.web.host,
        "--port",
        String(this.web.port),
        "--strictPort",
      ],
      {
        ...this.env,
        DEVBOX_E2E_VITE_CACHE: cache.ownedPath(),
        VITE_DEVBOX_INSTANCE: this.instance,
        VITE_DEVBOX_WS: this.gatewayUrl,
      },
    );
    await this.ready(async () => {
      if (!viteAnnounced(this.logs.get("vite") ?? "", this.web.port)) throw new Error("Vite has not bound");
      const response = await fetch(this.web.origin, { signal: AbortSignal.timeout(1_000), redirect: "error" });
      if (!response.ok) throw new Error(`Vite status ${response.status}`);
      if (response.headers.get("X-Devbox-E2E-Instance") !== this.instance) throw new Error("Unexpected Vite instance");
    });
  }
  diagnostics() {
    return [...this.logs]
      .map(([name, log]) => `${name}:\n${log}`)
      .join("\n")
      .replaceAll(this.token, "[redacted]");
  }
  close() {
    this.closing ??= this.teardown();
    return this.closing;
  }
  private async teardown() {
    try {
      const stopped = await Promise.allSettled(this.children.map(stop));
      // After the daemon, which starts them, and also when something above did not stop.
      stopped.push(...(await Promise.allSettled(agentHosts(this.instance).map(stopFixtureGroup))));
      const failed = stopped.find((result) => result.status === "rejected");
      if (failed?.status === "rejected") {
        if (this.workerCache) this.workerCache.preserve = true;
        throw failed.reason;
      }
      // Daemon restarts preserve sessions; only fixture teardown kills its exact server.
      this.logs.set("tmux", this.tmux.capture("before-cleanup"));
      await stopOwnedTmux(this.instance, this.env);
      this.ownCache?.close();
    } catch (error) {
      if (this.ownCache) {
        this.ownCache.preserve = true;
        this.ownCache.close();
      }
      this.logs.set("fixture", `Cleanup failed; inspect preserved HOME at ${this.home}`);
      throw error;
    } finally {
      try {
        this.logs.set("tmux", this.tmux.capture("after-cleanup"));
      } finally {
        this.runtime?.close();
      }
    }
    rmSync(this.home, { recursive: true, force: true });
  }
}

/** Chooses the scope in the project switcher, by the name it shows. */
export async function chooseScope(page: Page, name: string) {
  await page.keyboard.press("Control+Shift+O");
  const dialog = page.getByRole("dialog", { name: "프로젝트", exact: true });
  await dialog.getByRole("combobox", { name: "프로젝트 검색" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "프로젝트 전환" })).toHaveText(name);
}

export const test = base.extend<{ stack: Stack; runtimeEnabled: boolean }, { viteCache: ViteCache }>({
  runtimeEnabled: [false, { option: true }],
  viteCache: [
    async ({}, use) => {
      const cache = new ViteCache();
      try {
        if (measuring) measuredInstance = pageInstance(cache);
        await use(cache);
      } finally {
        cache.close();
      }
    },
    { scope: "worker" },
  ],
  baseURL: async ({}, use, info) => use(endpoints(info.parallelIndex).origin),
  stack: async ({ runtimeEnabled, viteCache }, use, info) => {
    if (measuring) reservePage();
    const stack = new Stack({ runtime: runtimeEnabled, parallelIndex: info.parallelIndex, viteCache });
    try {
      await stack.launch();
      await use(stack);
    } finally {
      let cleaned = false;
      try {
        await stack.close();
        cleaned = true;
      } finally {
        if (measuring) recordOutcome(info, cleaned);
        await info.attach("owned-process-logs", { body: stack.diagnostics(), contentType: "text/plain" });
      }
    }
  },
});
export { expect };

/** Loads `url` at the UI scale the settings page stores (`setUiScale`: root zoom and `--ui-zoom`). */
export async function showScale(page: Page, url: string, scale: number) {
  if (page.url() === "about:blank") await page.goto(url);
  await page.evaluate((value) => localStorage.setItem("devbox.uiScale", String(value)), scale);
  await page.goto(url);
  await expect.poll(() => page.evaluate(() => document.documentElement.style.zoom)).toBe(String(scale));
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.mouse.move(0, 0);
}

/** What is written in the composer of the conversation on screen. */
export const composerText = (page: Page) =>
  page.getByRole("textbox", { name: "에이전트에게 보낼 지시" }).evaluate((box) =>
    [...box.querySelectorAll(".cm-line")]
      // An empty one holds the placeholder.
      .map((line) => (line.querySelector(".cm-placeholder") ? "" : line.textContent))
      .join("\n"),
  );

/**
 * Presses Ctrl+C and gives the text of the clipboard. The context needs the clipboard permissions. It is the
 * clipboard of the headless browser, not that of the user.
 */
export async function copied(page: Page): Promise<string> {
  await page.evaluate(() =>
    // After the handlers of the app, which listen on the document.
    window.addEventListener(
      "copy",
      ({ clipboardData }) => Object.assign(window, { copiedText: clipboardData?.getData("text/plain") }),
      { once: true },
    ),
  );
  await page.keyboard.press("Control+C");
  const [own, text] = await page.evaluate(async () => [
    (window as { copiedText?: string }).copiedText,
    await navigator.clipboard.readText(),
  ]);
  // Nothing: no handler gave a text, and the browser copied by itself.
  if (own) expect(text).toBe(own);
  return text ?? "";
}

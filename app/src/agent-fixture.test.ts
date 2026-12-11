import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { Stack } from "../e2e/support";
import { stopOwnedTmux } from "../e2e/tmux-cleanup";

test("agent fixture owns Git identity, gamma repository, config and syntactically valid actual-hook script", () => {
  const fixture = new Stack();
  try {
    expect(fixture.env.HOME).toBe(fixture.home);
    expect(fixture.env.DEVBOX_NO_SCOPE).toBe("1");
    const repo = join(fixture.home, "projects/gamma");
    const git = (...args: string[]) =>
      execFileSync("git", ["-C", repo, ...args], { env: fixture.env })
        .toString()
        .trim();
    expect(git("branch", "--show-current")).toBe("main");
    expect(git("config", "user.name")).toBe("devbox-test");
    expect(git("config", "user.email")).toBe("test@devbox.invalid");
    expect(git("show", "HEAD:initial.txt")).toBe("initial");
    const config = join(fixture.env.XDG_CONFIG_HOME as string, "devbox");
    expect(readFileSync(join(config, "config.toml"), "utf8")).toContain('hooks="claude"');
    expect(existsSync(join(config, fixture.instance, "tmux.conf"))).toBe(true);
    expect(existsSync(join(fixture.home, ".config/devbox/config.toml"))).toBe(false);
    const script = join(fixture.home, "fake-tool.sh");
    execFileSync("bash", ["-n", script], { env: fixture.env });
    expect(readFileSync(script, "utf8")).toContain('"$DEVBOX_BIN" agent event --from claude');
    expect(fixture.children).toHaveLength(0);
  } finally {
    rmSync(fixture.home, { recursive: true, force: true });
  }
});

test("a repeated daemon stop leaves the gateway tracked for teardown", async () => {
  const stack = new Stack();
  const daemon = stack.start("daemon", "/bin/sleep", ["20"]);
  stack.daemon = daemon;
  const gateway = stack.start("gateway", "/bin/sleep", ["20"]);
  try {
    await stack.stopDaemon();
    await stack.stopDaemon();
    expect(stack.children).toEqual([gateway]);
  } finally {
    await stack.close();
    if (gateway.exitCode === null && gateway.signalCode === null) gateway.kill();
  }
});

test("an uncertain tmux shutdown preserves the fixture home and diagnostics", async () => {
  const stack = new Stack();
  try {
    execFileSync(
      stack.tmux.binary,
      ["-L", `devbox-${stack.instance}`, "-f", "/dev/null", "new-session", "-d", "sleep 20"],
      {
        env: stack.env,
        timeout: 5000,
      },
    );
    writeFileSync(join(stack.home, "bin/tmux"), "#!/bin/sh\necho 'cannot list owned panes' >&2\nexit 1\n");
    await expect(stack.close()).rejects.toThrow("cannot list owned panes");
    expect(existsSync(join(stack.home, "tmux-diagnostics"))).toBe(true);
    expect(stack.diagnostics()).toContain("after-cleanup");
    await expect(stack.close()).rejects.toThrow("cannot list owned panes");
    expect(existsSync(stack.home)).toBe(true);
  } finally {
    await stopOwnedTmux(stack.instance, { ...stack.env, PATH: dirname(stack.tmux.binary) });
    rmSync(stack.home, { recursive: true, force: true });
  }
});

test("teardown stops an owned descendant after its launcher has already exited", async () => {
  const stack = new Stack();
  const pidFile = join(stack.home, "child.pid");
  const child = stack.start("worker", "/bin/sh", ["-c", 'sleep 5 & echo $! > "$HOME/child.pid"']);
  try {
    await new Promise<void>((resolve) => child.once("exit", () => resolve()));
    const pid = Number(readFileSync(pidFile, "utf8"));
    expect(pid).toBeGreaterThan(1);
    await stack.close();
    const stat = `/proc/${pid}/stat`;
    if (existsSync(stat)) expect(readFileSync(stat, "utf8").split(") ")[1]).toMatch(/^[ZX] /);
  } finally {
    if (existsSync(stack.home)) await stack.close();
  }
});

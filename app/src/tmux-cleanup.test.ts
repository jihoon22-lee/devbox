import { promisify } from "node:util";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { stopOwnedTmux } from "../e2e/tmux-cleanup";

const mock = vi.hoisted(() => ({
  run: vi.fn(),
  unlink: vi.fn(),
  probe: vi.fn(),
  error: null as null | Error,
  listError: null as null | Error,
  socketExists: true,
}));
const instance = "test-0123456789ab";
vi.mock("node:fs", () => {
  const fs = {
    unlinkSync: mock.unlink,
    lstatSync: (path: string) => {
      const uid = process.getuid!();
      const parent = `/tmp/tmux-${uid}`;
      if (path === parent) return { uid: BigInt(uid), mode: 0o700n, dev: 1n, ino: 11n, isDirectory: () => true };
      if (path === `${parent}/devbox-${instance}`)
        return mock.socketExists ? { uid: BigInt(uid), dev: 1n, ino: 12n, isSocket: () => true } : undefined;
      throw new Error(`Unexpected tmux fixture path: ${path}`);
    },
  };
  return { ...fs, default: fs };
});
vi.mock("node:net", () => {
  const createConnection = () => {
    const probe = { once: vi.fn(), setTimeout: vi.fn() };
    probe.once.mockImplementation((event, listener) => {
      if (event === "error") queueMicrotask(() => listener(Object.assign(new Error("probe"), { code: mock.probe() })));
    });
    return probe;
  };
  return { createConnection, default: { createConnection } };
});
vi.mock("node:child_process", () => {
  const execFile = (
    command: string,
    args: string[],
    options: unknown,
    callback: (error: Error | null, stdout: string, stderr: string) => void,
  ) => {
    mock.run(command, args, options);
    callback(mock.error, "", "");
  };
  Object.defineProperty(execFile, promisify.custom, {
    value: async (...args: unknown[]) => {
      mock.run(...args);
      if ((args[1] as string[]).includes("list-panes") && mock.listError) throw mock.listError;
      if (mock.error) throw mock.error;
      if ((args[1] as string[]).includes("kill-server")) mock.socketExists = false;
      return { stdout: "", stderr: "" };
    },
  });
  return { execFile, default: { execFile } };
});
beforeEach(() => {
  mock.socketExists = true;
});
afterEach(() => {
  mock.run.mockClear();
  mock.probe.mockReset();
  mock.unlink.mockReset();
  mock.error = null;
  mock.listError = null;
});
test("cleanup targets only the exact owned tmux socket with a timeout and clean environment", async () => {
  await stopOwnedTmux("test-0123456789ab", { HOME: "/owned", TMUX: "shared", TMUX_TMPDIR: "/shared", PATH: "/bin" });
  expect(mock.run).toHaveBeenCalledWith("tmux", ["-L", "devbox-test-0123456789ab", "kill-server"], {
    env: { HOME: "/owned", PATH: "/bin" },
    timeout: 5000,
    maxBuffer: 4096,
  });
  await expect(stopOwnedTmux("main", {})).rejects.toThrow("unowned");
  expect(mock.run).toHaveBeenCalledTimes(2);
});
test("cleanup returns without running tmux when its owned socket is absent", async () => {
  mock.socketExists = false;
  await stopOwnedTmux(instance, {});
  expect(mock.run).not.toHaveBeenCalled();
});
test("an unexpected listing failure preserves the owned socket", async () => {
  mock.listError = Object.assign(new Error("permission denied"), { stderr: "permission denied" });
  await expect(stopOwnedTmux(instance, {})).rejects.toThrow("permission denied");
  expect(mock.socketExists).toBe(true);
  expect(mock.run).toHaveBeenCalledTimes(1);
});
test("an empty owned server is still killed and kill failures are preserved", async () => {
  mock.listError = Object.assign(new Error("empty"), { stderr: "no current target\n" });
  await expect(stopOwnedTmux("test-0123456789ab", {})).resolves.toBeUndefined();
  expect(mock.run).toHaveBeenCalledWith("tmux", ["-L", "devbox-test-0123456789ab", "kill-server"], expect.anything());
  mock.socketExists = true;
  mock.error = Object.assign(new Error("permission denied"), { stderr: "permission denied" });
  await expect(stopOwnedTmux("test-0123456789ab", {})).rejects.toThrow("permission denied");
});

test("a reset during shutdown requires a new refusal before removing the socket", async () => {
  mock.listError = Object.assign(new Error("stopped"), { stderr: "no server running" });
  mock.probe.mockReturnValueOnce("ECONNRESET").mockReturnValueOnce("ECONNREFUSED");
  await stopOwnedTmux(instance, {});
  expect(mock.probe).toHaveBeenCalledTimes(2);
  expect(mock.unlink).toHaveBeenCalledExactlyOnceWith(`/tmp/tmux-${process.getuid!()}/devbox-${instance}`);
});

test("a reset followed by a probe error preserves the socket", async () => {
  mock.listError = Object.assign(new Error("stopped"), { stderr: "no server running" });
  mock.probe.mockReturnValueOnce("ECONNRESET").mockReturnValueOnce("EACCES");
  await expect(stopOwnedTmux(instance, {})).rejects.toMatchObject({ code: "EACCES" });
  expect(mock.unlink).not.toHaveBeenCalled();
});

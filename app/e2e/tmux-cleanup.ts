import { execFile } from "node:child_process";
import { lstatSync, unlinkSync } from "node:fs";
import { createConnection } from "node:net";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";
import { ownedSessions, waitSessionShutdown } from "./pane-shutdown";

const run = promisify(execFile);
function absent(error: unknown) {
  const failure = error as NodeJS.ErrnoException & { stderr?: string };
  return failure.code === "ENOENT" || /no server running|No such file or directory/.test(failure.stderr ?? "");
}
// The product clears TMUX_TMPDIR before invoking tmux -L. Check the exact default
// Linux socket that belongs to this fixture, including one left by an exited server.
function captureSocket(instance: string) {
  if (!/^test-[a-f0-9]{12}$/.test(instance)) throw new Error("Refusing an unowned tmux instance");
  const uid = process.getuid!();
  const directory = `/tmp/tmux-${uid}`;
  const path = join(directory, `devbox-${instance}`);
  const parent = lstatSync(directory, { bigint: true, throwIfNoEntry: false });
  if (!parent) return;
  if (!parent.isDirectory() || parent.uid !== BigInt(uid) || (parent.mode & 0o077n) !== 0n)
    throw new Error("Preserving unsafe tmux socket directory");
  const entry = lstatSync(path, { bigint: true, throwIfNoEntry: false });
  if (!entry) return;
  if (!entry.isSocket() || entry.uid !== BigInt(uid)) throw new Error(`Preserving unexpected fixture socket: ${path}`);
  return { path, parent, entry };
}

export function requireUnusedTmuxSocket(instance: string) {
  const socket = captureSocket(instance);
  if (socket) throw new Error(`Fixture tmux socket already exists: ${socket.path}`);
}

async function socketMayBeActive(path: string): Promise<boolean> {
  return new Promise((resolve, reject) => {
    const probe = createConnection(path);
    probe.once("connect", () => {
      probe.destroy();
      resolve(true);
    });
    probe.once("error", (error: NodeJS.ErrnoException) => {
      if (error.code === "ECONNREFUSED" || error.code === "ENOENT") resolve(false);
      // tmux may reset a connection as it exits. Recheck ownership and probe again
      // within the existing deadline before removing anything.
      else if (error.code === "ECONNRESET") resolve(true);
      else reject(error);
    });
    probe.setTimeout(1000, () => probe.destroy(new Error("Timed out checking fixture socket")));
  });
}

function stillOwned(instance: string, original: NonNullable<ReturnType<typeof captureSocket>>) {
  const now = captureSocket(instance);
  if (!now) return false;
  if (
    now.parent.dev !== original.parent.dev ||
    now.parent.ino !== original.parent.ino ||
    now.entry.dev !== original.entry.dev ||
    now.entry.ino !== original.entry.ino
  )
    throw new Error(`Preserving replacement fixture socket: ${original.path}`);
  return true;
}

async function removeStoppedSocket(instance: string, original: NonNullable<ReturnType<typeof captureSocket>>) {
  const deadline = Date.now() + 1000;
  while (stillOwned(instance, original)) {
    if (!(await socketMayBeActive(original.path))) {
      if (stillOwned(instance, original)) {
        try {
          unlinkSync(original.path);
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
        }
      }
      return;
    }
    if (Date.now() >= deadline) throw new Error(`Preserving listening fixture socket: ${original.path}`);
    await delay(20);
  }
}

export async function stopOwnedTmux(instance: string, env: NodeJS.ProcessEnv) {
  const socket = captureSocket(instance);
  if (!socket) return;
  const cleanEnv = { ...env };
  delete cleanEnv.TMUX;
  delete cleanEnv.TMUX_TMPDIR;
  let panes: ReturnType<typeof ownedSessions> = [];
  try {
    const { stdout } = await run("tmux", ["-L", `devbox-${instance}`, "list-panes", "-a", "-F", "#{pane_pid}"], {
      env: cleanEnv,
      timeout: 5_000,
      maxBuffer: 4096,
    });
    const pids = stdout.trim() ? stdout.trim().split(/\s+/).map(Number) : [];
    if (pids.some((pid) => !Number.isSafeInteger(pid) || pid <= 0)) throw new Error("Invalid owned tmux pane PID");
    panes = ownedSessions(pids);
  } catch (error) {
    if (absent(error)) return removeStoppedSocket(instance, socket);
    // Closing the last task leaves an owned server with no current pane.
    // Still kill that server; do not turn other listing errors into success.
    if ((error as { stderr?: string }).stderr?.trim() !== "no current target") throw error;
  }
  try {
    if (stillOwned(instance, socket))
      await run("tmux", ["-L", `devbox-${instance}`, "kill-server"], {
        env: cleanEnv,
        timeout: 5_000,
        maxBuffer: 4096,
      });
  } catch (error) {
    if (!absent(error)) throw error;
  }
  await waitSessionShutdown(panes);
  await removeStoppedSocket(instance, socket);
}

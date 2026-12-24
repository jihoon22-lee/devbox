import { readdirSync, readFileSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";

export interface ProcessIdentity {
  pid: number;
  session: number;
  started: string;
  state: string;
}
function processIdentity(pid: number): ProcessIdentity | undefined {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const fields = stat
      .slice(stat.lastIndexOf(")") + 2)
      .trim()
      .split(/\s+/);
    if (fields.length < 20 || !/^\d+$/.test(fields[19]!) || !Number.isSafeInteger(Number(fields[3])))
      throw new Error(`Invalid process identity for owned pane ${pid}`);
    return { pid, session: Number(fields[3]), started: fields[19]!, state: fields[0]! };
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    // A process may disappear after stat is opened but before it is read.
    if (code === "ENOENT" || code === "ESRCH") return;
    throw error;
  }
}

export function ownedSessions(pids: number[]): ProcessIdentity[] {
  return pids.flatMap((pid) => {
    const process = processIdentity(pid);
    if (!process) throw new Error(`Cannot establish owned process ${pid} identity; preserving fixture HOME`);
    // tmux panes and detached fixture children lead separate sessions. Never wait on a shared host session.
    if (process.session !== pid) throw new Error(`Owned process ${pid} does not own its process session`);
    return [process];
  });
}

class ShutdownTimeout extends Error {}

/** Kill-server replies before pane HUP/EXIT finalizers finish writing fixture HOME. */
export async function waitSessionShutdown(owned: ProcessIdentity[], timeout = 5000): Promise<void> {
  if (!owned.length) return;
  const deadline = Date.now() + timeout;
  const terminated = new Set<string>();
  // Scans in a row without a live member, and the clean ones among them.
  let empty = 0;
  let clean = 0;
  while (true) {
    const sessions = new Set(
      owned
        .filter((pane) => {
          const current = processIdentity(pane.pid);
          // A reused root PID belongs to a new session, not this fixture.
          return !current || current.started === pane.started;
        })
        .map((pane) => pane.session),
    );
    let raced = false;
    let ending = false;
    const live: ProcessIdentity[] = [];
    for (const name of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
      const process = processIdentity(Number(name));
      if (!process) {
        raced = true;
        continue;
      }
      if (!sessions.has(process.session)) continue;
      if (["Z", "X"].includes(process.state)) {
        const identity = `${process.pid}:${process.started}`;
        if (!terminated.has(identity)) ending = true;
        terminated.add(identity);
      } else live.push(process);
    }
    // A listed process may fork a finalizer and exit before stat is read. Its child was absent
    // from that directory snapshot, and the next scan sees it. A busy PC loses some process of
    // its own in every scan, so raced scans count too, but it then takes five of them.
    if (!live.length && !ending) {
      empty++;
      clean = raced ? 0 : clean + 1;
      if (clean >= 2 || empty >= 5) return;
    } else empty = clean = 0;
    if (Date.now() >= deadline)
      throw new ShutdownTimeout(
        `Owned processes did not stop; preserving fixture HOME: ${live.map((process) => process.pid).join(", ") || "process snapshot changed during enumeration"}`,
      );
    await delay(20);
  }
}

/** The E2E daemon, gateway and Vite each start detached in a new session and process group. */
export async function stopFixtureGroup(owner: ProcessIdentity) {
  const signalGroup = (signal: NodeJS.Signals) => {
    const current = processIdentity(owner.pid);
    if (current && current.started !== owner.started) return;
    try {
      process.kill(-owner.pid, signal);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "ESRCH") throw error;
    }
  };
  signalGroup("SIGTERM");
  try {
    await waitSessionShutdown([owner]);
  } catch (error) {
    if (!(error instanceof ShutdownTimeout)) throw error;
    signalGroup("SIGKILL");
    await waitSessionShutdown([owner]);
  }
}

/** The tool hosts of a test instance. They outlive its daemon, each in a session of its own. */
export function agentHosts(instance: string): ProcessIdentity[] {
  return readdirSync("/proc")
    .filter((name) => /^\d+$/.test(name) && isAgentHost(name, instance))
    .flatMap((name) => processIdentity(Number(name)) ?? []);
}
function isAgentHost(pid: string, instance: string) {
  try {
    const words = readFileSync(`/proc/${pid}/cmdline`, "utf8").split("\0");
    const at = words.indexOf("--instance");
    return at !== -1 && words[at + 1] === instance && words[at + 2] === "agent-host";
  } catch {
    // It ended, or belongs to another user.
    return false;
  }
}

import { ownedSessions, stopFixtureGroup, waitSessionShutdown } from "../e2e/pane-shutdown";

const processes = vi.hoisted(() => new Map<number, string>());
const hooks = vi.hoisted(() => ({ afterList: undefined as (() => void) | undefined, missingCode: "ENOENT" }));
vi.mock("node:fs", () => {
  const fs = {
    readdirSync: () => {
      const ids = [...processes.keys()].map(String);
      hooks.afterList?.();
      return ids;
    },
    readFileSync: (path: string) => {
      const result = processes.get(Number(path.split("/")[2]));
      if (result === undefined) throw Object.assign(new Error("gone"), { code: hooks.missingCode });
      return result;
    },
  };
  return { ...fs, default: fs };
});
function stat(pid: number, session = pid, started = "1", state = "S") {
  return `${pid} (owned ) pane) ${[state, "1", String(pid), String(session), ...Array(15).fill("0"), started].join(" ")}`;
}
afterEach(() => {
  processes.clear();
  hooks.afterList = undefined;
  hooks.missingCode = "ENOENT";
});

test.each(["ENOENT", "ESRCH"])("%s cannot establish ownership but permits a fresh shutdown scan", async (code) => {
  hooks.missingCode = code;
  expect(() => ownedSessions([100])).toThrow("Cannot establish owned process");
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  let scans = 0;
  hooks.afterList = () => {
    scans++;
    processes.delete(100);
  };
  await expect(waitSessionShutdown(owned, 100)).resolves.toBeUndefined();
  expect(scans).toBe(3); // Two clean scans after the raced one.
});

test("a PC on which every scan is raced is empty after five scans without a member", async () => {
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  processes.delete(100);
  processes.set(500, stat(500));
  let next = 500;
  // Another program's process is listed and gone before it is read, in every scan.
  hooks.afterList = () => {
    processes.delete(next);
    next++;
    processes.set(next, stat(next));
  };
  await expect(waitSessionShutdown(owned, 5000)).resolves.toBeUndefined();
  expect(next - 500).toBe(5);
});

test.each(["EACCES", "EIO"])("unexpected %s stat failures preserve the fixture", async (code) => {
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  hooks.missingCode = code;
  processes.delete(100);
  expect(() => ownedSessions([100])).toThrow("gone");
  await expect(waitSessionShutdown(owned, 100)).rejects.toMatchObject({ code });
});

test("ownership requires the pane to lead its session and PID reuse never claims a new session", async () => {
  expect(() => ownedSessions([100])).toThrow("Cannot establish owned process");
  processes.set(100, stat(100, 99));
  expect(() => ownedSessions([100])).toThrow("does not own");
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  processes.set(100, stat(100, 100, "2"));
  processes.set(101, stat(101, 100, "3"));
  await expect(waitSessionShutdown(owned, 100)).resolves.toBeUndefined();
});

test("surviving orphan finalizers fail bounded shutdown visibly; unrelated sessions and zombies do not block", async () => {
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  processes.delete(100);
  processes.set(101, stat(101, 100, "2"));
  await expect(waitSessionShutdown(owned, 0)).rejects.toThrow("preserving fixture HOME: 101");
  processes.set(101, stat(101, 100, "2", "Z"));
  processes.set(200, stat(200));
  await expect(waitSessionShutdown(owned, 100)).resolves.toBeUndefined();
});

test.each(["ENOENT", "ESRCH", "zombie"])(
  "a pane that forks after directory enumeration then becomes %s cannot hide its orphan",
  async (state) => {
    processes.set(100, stat(100));
    const owned = ownedSessions([100]);
    hooks.afterList = () => {
      hooks.afterList = undefined;
      processes.set(101, stat(101, 100, "2"));
      if (state !== "zombie") {
        hooks.missingCode = state;
        processes.delete(100);
      } else processes.set(100, stat(100, 100, "1", "Z"));
    };
    await expect(waitSessionShutdown(owned, 100)).rejects.toThrow("preserving fixture HOME: 101");
  },
);

test("successive finalizer forks each require fresh enumeration", async () => {
  processes.set(100, stat(100));
  const owned = ownedSessions([100]);
  let parent = 100;
  hooks.afterList = () => {
    processes.delete(parent);
    parent++;
    processes.set(parent, stat(parent, 100, String(parent)));
    if (parent === 102) hooks.afterList = undefined;
  };
  await expect(waitSessionShutdown(owned, 100)).rejects.toThrow("preserving fixture HOME: 102");
});

test("a reused detached launcher PID never receives group teardown signals", async () => {
  processes.set(100, stat(100));
  const [owned] = ownedSessions([100]);
  processes.set(100, stat(100, 100, "2"));
  const signal = vi.spyOn(process, "kill").mockReturnValue(true);
  await stopFixtureGroup(owned!);
  expect(signal).not.toHaveBeenCalled();
});

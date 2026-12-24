import type { AgentTask } from "../features/agents/model";
import type { Session } from "../features/terminal/useSessions";
import { firstItems } from "./firstItems";

const task = (id: string, over: Partial<AgentTask>) =>
  ({ id, state: "running", updatedMs: 1, attention: null, ...over }) as AgentTask;
const shell = (id: string, over: Partial<Session> = {}) =>
  ({ id, kind: "shell", alive: true, createdMs: 1, ...over }) as Session;
const ids = (items: { target: { id: string } }[]) => items.map((item) => item.target.id);

test("waiting tasks come longest first, the rest of the open work newest first and eight at most", () => {
  const { waiting, recent } = firstItems(
    [
      task("new", { state: "waiting", updatedMs: 900 }),
      // The time it began to wait counts, not the last change of the task.
      task("old", { state: "waiting", updatedMs: 950, attention: { atMs: 100 } as AgentTask["attention"] }),
      task("mid", { state: "waiting", updatedMs: 500 }),
      task("done", { state: "closed", updatedMs: 999 }),
    ],
    [
      shell("ended", { alive: false, createdMs: 999 }),
      shell("own", { kind: "agent", createdMs: 999 }),
      ...Array.from({ length: 10 }, (_, index) => shell(`s${index}`, { createdMs: index })),
    ],
  );
  expect(ids(waiting)).toEqual(["old", "mid", "new"]);
  expect(waiting[0]!.atMs).toBe(100);
  expect(ids(recent)).toEqual(["s9", "s8", "s7", "s6", "s5", "s4", "s3", "s2"]);
});

test("an open task that does not wait for input is recent work", () => {
  const { waiting, recent } = firstItems(
    [task("idle", { state: "idle", updatedMs: 5 })],
    [shell("s", { createdMs: 9 })],
  );
  expect(waiting).toEqual([]);
  expect(recent.map((item) => [item.target.kind, item.atMs])).toEqual([
    ["terminal", 9],
    ["agent", 5],
  ]);
});

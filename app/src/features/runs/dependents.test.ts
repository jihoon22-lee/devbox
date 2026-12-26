import type { Definition, RunDef } from "../../rpc/gen/rpc";
import { keptBy, schedulesReaching } from "./dependents";

const run = (kind: "task" | "service", id: string, ...dependsOn: string[]) =>
  ({ source: "thisPc", def: { kind, id, dependsOn } as unknown as RunDef }) satisfies Definition;
const schedule = (id: string, task: string): Definition => ({
  source: "thisPc",
  def: { kind: "schedule", id, task, cron: "0 9 * * *", tz: null, missed: "skip" },
});
const ids = (defs: Definition[]) => defs.map(({ def }) => def.id);

test("a definition is kept by all that name it, and by nothing that only leads to them", () => {
  const defs = [run("service", "db"), run("task", "build", "db"), schedule("nightly", "build"), run("task", "other")];
  expect(ids(keptBy({ defs, shadowed: [] }, "db"))).toEqual(["build"]);
  expect(ids(keptBy({ defs, shadowed: [] }, "build"))).toEqual(["nightly"]);
  expect(keptBy({ defs, shadowed: [] }, "nightly")).toEqual([]);
});

test("one that a deleted definition hides takes its place, if it can", () => {
  const defs = [run("task", "build"), run("task", "pack", "build"), schedule("nightly", "build")];
  expect(keptBy({ defs, shadowed: [run("task", "build")] }, "build")).toEqual([]);
  // A schedule starts tasks alone.
  expect(ids(keptBy({ defs, shadowed: [run("service", "build")] }, "build"))).toEqual(["nightly"]);
  expect(ids(keptBy({ defs, shadowed: [schedule("build", "other")] }, "build"))).toEqual(["pack", "nightly"]);
});

test("a schedule is reached through every step before its task", () => {
  const defs = [
    schedule("nightly", "build"),
    run("task", "build", "prepare"),
    run("task", "prepare", "db"),
    run("service", "db"),
    schedule("weekly", "other"),
    run("task", "other"),
  ];
  expect(schedulesReaching(defs, "db")).toEqual(["nightly"]);
  expect(schedulesReaching(defs, "other")).toEqual(["weekly"]);
  expect(schedulesReaching(defs, "nightly")).toEqual([]);
});

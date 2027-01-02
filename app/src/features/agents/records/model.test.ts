import type { Run } from "../../../rpc/gen/rpc";
import { runFixture } from "../../runs/test-wire";
import { task } from "../test-fixtures";
import { proofLines, recipeCriteria, scopedRuns } from "./model";

const job = task("task");
const run: Run = { ...runFixture, id: "new", projectId: "a", agentId: job.id, kind: "task", defId: "unit" };

test("a recipe keeps the check definition once and never carries a previous acknowledgement", () => {
  const conditions = recipeCriteria(
    [
      { label: "직접", source: { kind: "manual", checked: true } },
      { label: "검토", source: { kind: "review", reviewed: true } },
      { label: "이전 수신", source: { kind: "result", task: "old-delegated-task" } },
      { label: "단위", source: { kind: "check", definition: "unit" } },
    ],
    run,
  );
  expect(conditions).toEqual([
    { label: "직접", source: { kind: "manual", checked: false } },
    { label: "검토", source: { kind: "review", reviewed: false } },
    { label: "이전 수신", source: { kind: "manual", checked: false } },
    { label: "단위", source: { kind: "check", definition: "unit" } },
  ]);
  expect(recipeCriteria([], run)[0]?.source).toEqual({ kind: "check", definition: "unit" });
});

test("a task cannot claim another task's unresolved failure, even in the same project", () => {
  const old: Run = { ...run, id: "old", state: "failed", defId: "lint" };
  const other = { ...old, id: "foreign", agentId: "other" };
  const runs = scopedRuns(job, [run, old, other, { ...old, id: "different", projectId: "b" }]);
  expect(runs).toEqual([run, old]);
  const evidence = {
    run: {
      ...run,
      state: "exited" as const,
      attemptId: "t",
      exit: { code: 0, by: "wrapper" as const, attemptId: "t", endedMs: 5 },
    },
    validity: "changedAfter" as const,
    before: null,
    after: null,
    current: null,
    previous: null,
    rechecks: [],
    unresolved: [
      { definition: "lint", runId: "old" },
      { definition: "lint", runId: "foreign" },
    ],
    historyLimited: false,
    recheck: null,
  };
  const shown = proofLines(evidence, runs, true, true).join("\n");
  expect(shown).toContain("검사 후 변경");
  expect(shown).toContain("old");
  expect(shown).not.toContain("foreign");
  expect(shown).not.toContain("통과");
  expect(proofLines(evidence, runs, false, false)).toEqual([]);
});

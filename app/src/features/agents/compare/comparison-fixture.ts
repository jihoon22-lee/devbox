import type { ChangeRange, ComparedFile, TaskComparison, VerificationEvidence } from "../../../rpc/gen/rpc";
import { runFixture } from "../../runs/test-wire";

export const revision = "a".repeat(40);
export const range = (changes: Partial<ChangeRange> = {}): ChangeRange => ({
  oldStart: 4,
  oldCount: 2,
  newStart: 4,
  newCount: 3,
  contribution: "ai",
  generation: 1,
  turn: "g1-t1",
  ...changes,
});
export const file = (changes: Partial<ComparedFile> = {}): ComparedFile => ({
  path: "src/build.ts",
  inWorkdir: true,
  oldPath: null,
  status: "modified",
  staged: false,
  unstaged: false,
  untracked: false,
  conflicted: false,
  additions: 3,
  deletions: 2,
  revision: "2".repeat(64),
  ranges: [range()],
  reason: null,
  ...changes,
});
export const item = (id: string, changes: Partial<TaskComparison> = {}): TaskComparison => ({
  id,
  archived: false,
  repository: "private-fs-id",
  worktree: "private-worktree-" + id,
  baseOid: revision,
  headOid: "b".repeat(40),
  expect: "review-" + id,
  dirty: false,
  files: [file()],
  reason: null,
  ...changes,
});
export const proof = (id: string, defId: string, code = 0): VerificationEvidence => {
  const snapshot = {
    checkout: "private-worktree-" + id,
    head: "b".repeat(40),
    index: "i",
    changes: "p",
    worktree: "w",
    definition: "definition-" + defId,
  };
  return {
    run: {
      ...runFixture,
      id: "run-" + id + "-" + defId,
      projectId: "a",
      defId,
      kind: "task",
      agentId: id,
      state: "exited",
      attemptId: "attempt",
      exit: { code, endedMs: 2, by: "wrapper", attemptId: "attempt" },
    },
    before: snapshot,
    after: snapshot,
    current: snapshot,
    validity: "current",
    rechecks: [],
    previous: null,
    recheck: null,
    unresolved: [],
    historyLimited: false,
  };
};

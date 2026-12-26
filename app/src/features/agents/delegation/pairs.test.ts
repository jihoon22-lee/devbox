import type { Rights } from "../../../rpc/gen/rpc";
import { chatReady } from "../test-fixtures";
import { nameFor, type PairDraft, problemOf } from "./pairs";

const levels: Rights[] = ["reads", "edits", "all"];
const table: [string, string, number, number][] = [
  ["codex", "read-only", 1, 1],
  ["codex", "workspace", 2, 2],
  ["codex", "full", 3, 3],
  ["claude", "plan", 1, 1],
  ["claude", "default", 1, 1],
  ["claude", "acceptEdits", 2, 2],
  ["claude", "bypassPermissions", 3, 3],
  ["opencode", "ask", 1, 1],
  ["antigravity", "plan", 1, 1],
  ["antigravity", "default", 1, 1],
  ["antigravity", "accept-edits", 2, 3],
  ["pi", "unasked", 3, 3],
  ["omp", "always-ask", 1, 1],
  ["omp", "write", 2, 3],
  ["omp", "yolo", 3, 3],
];

test.each(table)("parent limits for %s %s", (profile, value, parent, child) => {
  const pair: PairDraft = {
    name: profile,
    profile,
    settings: { permission: value },
    confirm: true,
    shared: false,
    place: { kind: "folder", path: "/target" },
  };
  const support = chatReady({
    permissions: [{ value, label: value, note: "" }],
    steps: [{ value, parent: levels[parent - 1]!, child: levels[child - 1]! }],
  });
  for (const [index, step] of levels.entries()) {
    expect(problemOf(pair, step, support)).toBe(child > index + 1 ? "wider" : undefined);
  }
  expect(problemOf(pair, undefined, support)).toBe("permission");
  expect(problemOf(pair, "all", { ...support, steps: [] })).toBe("permission");
  expect(problemOf({ ...pair, settings: {} }, "all", support)).toBe("permission");
});

test("nameFor distinguishes targets with the same tool", () => {
  expect(nameFor("Claude Code", [])).toBe("Claude Code");
  expect(nameFor("Claude Code", ["Claude Code", "Claude Code 3"])).toBe("Claude Code 2");
});

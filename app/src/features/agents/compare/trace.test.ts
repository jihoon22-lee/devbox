import type { RpcClient } from "../../../rpc/client";
import { file, item, range, revision } from "./comparison-fixture";
import { asTrace, checkExport, traceIndex } from "./trace";

const now = new Date("2027-01-01T09:00:00Z");
const identity = { id: "first", projectId: "registered", tool: "codex", model: "model-v1", generation: 1 };
const options = { when: now, stamp: crypto.randomUUID(), annotations: new Map(), compact: false };
test("a trace groups verified ranges, records its revision and discloses no conversation or worktree identity", () => {
  const comparison = item("first", { files: [file({ ranges: [range(), range({ oldStart: 12, newStart: 13 })] })] });
  const meta = { ...identity, prompt: "내 지시", workdir: "/home/local/repo", token: "private" };
  const result = asTrace(comparison, meta, options);
  expect(result).toMatchObject({
    version: "0.1.0",
    id: options.stamp,
    timestamp: now.toISOString(),
    vcs: { type: "git", revision: comparison.headOid },
    metadata: {
      devbox: { task: "first", project: "registered", base: revision, tool: "codex", observed_model: "model-v1" },
    },
  });
  const list = result.files[0]!.conversations;
  expect(list).toHaveLength(1);
  expect(list[0]?.contributor.type).toBe("ai");
  expect(list[0]?.ranges).toEqual([
    { start_line: 4, end_line: 6 },
    { start_line: 13, end_line: 15 },
  ]);
  expect(JSON.stringify(result)).toContain("g1-t1");
  expect(JSON.stringify(result)).not.toMatch(/private|내 지시|\/home|review-first|\bprompt\b/);
  expect(asTrace(comparison, meta, { ...options, compact: true }).version).toBe("0.1");
});
test("deletions use the base, unsaved edits have no commit claim and attribution needs a witness", () => {
  const snapshot = item("first", {
    dirty: true,
    files: [
      file({
        path: "moved.ts",
        oldPath: "old.ts",
        ranges: [
          range({ contribution: "unknown", turn: null }),
          range({ turn: null, oldStart: 7, newStart: 9 }),
          range({ oldStart: 13, newStart: 14, newCount: 0 }),
        ],
      }),
    ],
  });
  const result = asTrace(snapshot, identity, options);
  expect(result.vcs).toBeUndefined();
  expect(result.files[0]?.conversations.every((c) => c.contributor.type === "unknown")).toBe(true);
  expect(result.files[0]!.conversations.flatMap((c) => c.ranges)).toHaveLength(2);
  expect(result.metadata.devbox.deletions).toEqual([
    expect.objectContaining({ path: "old.ts", start_line: 13, end_line: 14 }),
  ]);
  expect(result.metadata.devbox.working_copy).toBe(true);
});
test("manual range assignments do not taint another file, another turn, or a later snapshot", () => {
  const first = item("first", { files: [file(), file({ path: "b.ts" }), file({ path: "c.ts" })] });
  const annotations = new Map([
    [traceIndex(first, 0, 0), "human" as const],
    [traceIndex(first, 1, 0), "mixed" as const],
  ]);
  const result = asTrace(first, identity, { ...options, annotations });
  expect(result.files.map((f) => f.conversations[0]?.contributor.type)).toEqual(["human", "mixed", "ai"]);
  const other = asTrace({ ...first, expect: "changed" }, identity, { ...options, annotations });
  expect(other.files[0]?.conversations[0]?.contributor.type).toBe("ai");
});
test.each([
  "/home/user/secret",
  "../outside",
  "C:\\users\\test",
  "dir/./file",
  "a\nb",
  "\\\\wsl\\private",
  "name\u202ecmd",
])("export rejects unsafe path %j", (path) => {
  expect(() => asTrace(item("first", { files: [file({ path })] }), identity, options)).toThrow();
});
test("missing change facts, unrelated tasks and impossible line numbers cannot become a trace", () => {
  expect(() => asTrace(item("first", { reason: "changed" }), identity, options)).toThrow();
  expect(() => asTrace(item("other"), identity, options)).toThrow();
  expect(() =>
    asTrace(item("first", { files: [file({ ranges: [range({ newStart: 0 })] })] }), identity, options),
  ).toThrow();
});
test("download requires a fresh snapshot and a successful full secret screen", async () => {
  const original = item("first");
  let current = original;
  let secret = false;
  const call = vi.fn(async (method: string, p: { text: string }) => {
    if (method === "agents.compare") return { items: [current], overlaps: [] };
    if (method === "secrets.mask")
      return {
        text: secret ? p.text.replaceAll("build", "[가림]") : p.text,
        count: Number(secret && p.text.includes("build")),
      };
    throw new Error("no other access");
  });
  const client = { call } as unknown as RpcClient;
  const review = asTrace(original, identity, options);
  const safe = () => checkExport(client, original, review, new AbortController().signal);
  expect(JSON.parse(await safe())).toEqual(review);
  secret = true;
  await expect(safe()).rejects.toThrow();
  secret = false;
  current = item("first", { expect: "later" });
  await expect(safe()).rejects.toThrow();
  expect(new Set(call.mock.calls.map(([k]) => k))).toEqual(new Set(["agents.compare", "secrets.mask"]));
});

test("a frozen closed review keeps the saved revision even after the worktree disappears", () => {
  const record = asTrace(item("first", { archived: true, dirty: null, worktree: null }), identity, options);
  expect(record.vcs?.revision).toBe("b".repeat(40));
  expect(record.metadata.devbox.working_copy).toBe(false);
});

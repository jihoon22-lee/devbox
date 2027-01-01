import type { RpcClient } from "../../../rpc/client";
import { chatTask } from "../test-fixtures";
import { file, item, proof } from "./comparison-fixture";
import { comparisonWarnings, loadComparison, totals, usageText } from "./model";

function simulated() {
  const answer = { kind: "answer", position: 9, label: "첫 결과", atMs: 10 };
  const one = proof("a", "check"),
    two = proof("b", "check");
  const fail = proof("a", "unresolved", 3);
  one.unresolved = [{ runId: fail.run.id, definition: fail.run.defId }];
  const runData = [one, two, fail, proof("not-picked", "stolen", 99)];
  const base = [item("b"), item("a")];
  const call = vi.fn(
    async (method: string, p: { ids?: string[]; id?: string; runId?: string; agentId?: string; text?: string }) => {
      const id = p.id ?? "";
      switch (method) {
        case "agents.compare":
          return { items: base, overlaps: [] };
        case "agents.get":
          return { ...chatTask(id), prompt: "감춰진 지시", sessionId: "private" };
        case "agents.outline":
          return { rows: [{ kind: "user", label: "미전송 글", position: 10 }, answer], before: null };
        case "agents.conversation":
          return { id, tool: "claude", generation: 1, reported: { model: "foo" } };
        case "agents.usage":
          return {
            tokens:
              id === "a"
                ? { input: 1200, output: 20, cacheRead: 1, cacheWrite: 2, reportedCostNanoUsd: 8010000 }
                : null,
            truncated: false,
          };
        case "agents.criteria":
          return {
            id,
            items: [
              { status: id === "a" ? "passed" : "unknown", label: "수동", source: { kind: "manual", checked: true } },
            ],
          };
        case "runtime.runs":
          return { items: runData.map((row) => row.run) };
        case "runtime.evidence":
          return runData.find((row) => row.run.id === p.runId);
        case "secrets.mask":
          return { text: p.text, count: 0 };
        default:
          throw Error("unexpected read");
      }
    },
  );
  return { client: { call } as unknown as RpcClient, call, base, one, two, fail };
}
const signal = () => new AbortController().signal;
test("the chooser compares only the requested ids and never fetches whole transcripts", async () => {
  const { client, call } = simulated();
  const { rows } = await loadComparison(client, ["a", "b"], signal());
  expect(rows.map((row) => row.edits.id)).toEqual(["a", "b"]);
  expect(rows[0]?.summary?.label).toBe("첫 결과");
  expect(rows[0]?.identity.model).toBe("foo");
  expect(rows[0]?.checks?.failures).toHaveLength(1);
  expect(rows[0]?.checks?.entries).toHaveLength(2);
  expect(rows[1]?.checks?.entries).toHaveLength(1);
  expect(usageText(rows[0]?.usage).cost).toContain("0.00801");
  expect(usageText(rows[1]?.usage)).toEqual({ cost: "알 수 없음", tokens: "알 수 없음" });
  expect(usageText({ tokens: rows[0]!.usage!.tokens, truncated: true }).cost).toBe("알 수 없음");
  expect(JSON.stringify(rows)).not.toMatch(/감춰진 지시|미전송 글|sessionId|stolen/);
  expect(call.mock.calls.some(([method]) => method === "agents.timeline")).toBe(false);
  expect(call.mock.calls.some(([, p]) => p.runId?.includes("not-picked"))).toBe(false);
  expect(comparisonWarnings(rows)).toContain("검사 범위가 다릅니다.");
});
test("fresh code, failed checks, partial histories and different base revisions are separate facts", async () => {
  const { client, base, one, fail } = simulated();
  base[0]!.baseOid = "c".repeat(40);
  one.historyLimited = true;
  fail.run.agentId = "else";
  const { rows } = await loadComparison(client, ["a", "b"], signal());
  const warnings = comparisonWarnings(rows);
  expect(warnings).toContain("기준 커밋이 다릅니다.");
  expect(warnings).toContain("일부 검사 기록만 확인했습니다.");
  expect(rows[0]?.checks?.failures.map((f) => f.runId)).not.toContain(fail.run.id);
  expect(
    totals(
      item("a", { files: [file(), file({ path: "binary", reason: "binary", deletions: null, additions: null })] }),
    ),
  ).toEqual({ files: 2, additions: 3, deletions: 2, partial: true });
});
test("queries with an invalid or missing identity never fetch another task", async () => {
  const { client, call, base } = simulated();
  for (const ids of [[], ["a", "a"], ["first", "b", "c", "d", "e"]])
    await expect(loadComparison(client, ids, signal())).rejects.toThrow();
  expect(call).not.toHaveBeenCalled();
  base.pop();
  await expect(loadComparison(client, ["a", "b"], signal())).rejects.toThrow();
  expect(call.mock.calls.map(([method]) => method)).toEqual(["agents.compare"]);
});
test("unknown totals, missing history and failed model lookups remain unknown", async () => {
  const { client, call } = simulated();
  const original = call.getMockImplementation()!;
  call.mockImplementation(async (method, params) => {
    if (["agents.usage", "agents.criteria", "runtime.runs", "agents.outline", "agents.conversation"].includes(method))
      throw new Error("missing");
    return original(method, params);
  });
  const { rows } = await loadComparison(client, ["a", "b"], signal());
  expect(rows[0]).toMatchObject({ identity: { id: "a" } });
  expect(rows[0]?.checks).toBeUndefined();
  expect(rows[0]?.summary).toBeUndefined();
  expect(rows[0]?.criteria).toBeUndefined();
  expect(rows[0]?.identity.model).toBeUndefined();
  expect(comparisonWarnings(rows)).toContain("검사 범위를 확인할 수 없습니다.");
});

test("an agent-test run is proof even when no project task definition was used", async () => {
  const { client, one } = simulated();
  one.run.kind = "agentTest";
  const { rows } = await loadComparison(client, ["a", "b"], signal());
  expect(rows[0]?.checks?.entries.find((e) => e.runId === one.run.id)?.label).toBe("현재 코드에서 통과");
});

test("a missing latest preview does not select a previous answer for handover", async () => {
  const { client, call } = simulated();
  const next = call.getMockImplementation()!;
  call.mockImplementation(async (method, p) =>
    method === "agents.outline"
      ? {
          rows: [
            { kind: "answer", position: 10, atMs: 11, label: "" },
            { kind: "answer", position: 9, label: "이전 결과", atMs: 10 },
          ],
          before: null,
        }
      : next(method, p),
  );
  const { rows } = await loadComparison(client, ["a", "b"], signal());
  expect(rows[0]?.summary).toBeUndefined();
});
test.each(["archived", "different checkout", "another head", "missing"])(
  "a successful check of %s code cannot certify this comparison",
  async (kind) => {
    const { client, base, one } = simulated();
    const selected = base.find((row) => row.id === "a")!;
    if (kind === "archived") selected.archived = true;
    if (kind === "another head") selected.headOid = "c".repeat(40);
    if (kind === "different checkout") selected.worktree = "other";
    if (kind === "missing") one.current = null;
    const { rows } = await loadComparison(client, ["a", "b"], signal());
    expect(rows[0]?.checks?.entries.find((e) => e.runId === one.run.id)?.label).not.toBe("현재 코드에서 통과");
  },
);
test("the same head can change after file review and before reading checks", async () => {
  const { client, call } = simulated();
  const next = call.getMockImplementation()!;
  let reads = 0;
  call.mockImplementation(async (method, p) =>
    method === "agents.compare" && ++reads === 2
      ? {
          items: [item("a", { expect: "same HEAD new changes" }), item("b")],
          overlaps: [],
        }
      : next(method, p),
  );
  await expect(loadComparison(client, ["a", "b"], signal())).rejects.toThrow();
});

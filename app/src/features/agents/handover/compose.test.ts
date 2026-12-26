import type { RpcClient } from "../../../rpc/client";
import { chatTask } from "../test-fixtures";
import { collect, type HandoverFacts } from "./collect";
import { handoverText } from "./compose";
import { maskHandover } from "./maskHandover";

const text = (facts: HandoverFacts) => handoverText(facts, [2], facts.left);
const task = { ...chatTask("c"), prompt: "" };
function mock(read: (method: string, params: Record<string, unknown>) => unknown) {
  return { call: vi.fn(async (method, params) => read(method, params)) } as unknown as RpcClient;
}
test("nothing_else_is_put_in", async () => {
  const client = mock((method, params) => {
    switch (method) {
      case "agents.timeline":
        return params.before
          ? {
              items: [{ position: 1, body: { kind: "user", text: "첫 지시", images: [{ name: "그림" }] } }],
              more: false,
            }
          : {
              items: [
                { position: 2, body: { kind: "answer", text: "결정한 것" } },
                { position: 3, body: { kind: "command", command: "비공개", output: { text: "출력에만 있는 말" } } },
                { position: 4, body: { kind: "answer", text: "고르지 않은 답" } },
                { position: 5, body: { kind: "notice", code: "turnFailed", text: "오류\n내부 로그" } },
              ],
              more: true,
            };
      case "runtime.runs":
        return {
          items: [
            { defId: "검사", state: "failed", startedMs: 40, env: "환경 변수" },
            { defId: "검사", state: "exited", exit: { code: 0 }, startedMs: 10 },
          ],
        };
      case "agents.changes":
        return { files: [{ path: "foo\u202e", status: "modified", diff: "파일 내용" }] };
      default:
        throw Error();
    }
  });
  const facts = await collect(client, task);
  expect(facts.answers.map((a) => a.position)).toEqual([4, 2]);
  expect(facts.goal).toBe("첫 지시");
  expect(facts.left).toContain("답변을 끝내지 못했습니다");
  expect(facts.checks).toEqual([{ name: "검사", result: "failed", atMs: 40 }]);
  expect(text(facts)).toContain("결정한 것");
  expect(text(facts)).toContain("foo\\u{202e}");
  expect(text(facts)).not.toMatch(/비공개|그림|출력에만|환경 변수|고르지 않은|내부 로그|파일 내용/);
  expect(handoverText(facts, [], "")).toContain("(고르지 않음)");
});
test("unrun_is_not_passed", async () => {
  const facts = await collect(
    mock(() => {
      throw Error();
    }),
    task,
  );
  expect(text(facts)).toContain("검증 결과\n읽지 못함");
  expect(text(facts)).toContain("변경 파일\n읽지 못함");
  expect(text({ ...facts, checks: [], files: [] })).toContain("검증 결과\n미실행");
  expect(text({ ...facts, checks: [], files: [] })).toContain("변경 파일\n없음");
});
test("ten pages and thirty turns, newest first, leave a note for earlier turns", async () => {
  let turns = 0,
    pages = 0;
  const client = mock((method, params) => {
    if (method === "agents.timeline") {
      pages++;
      return {
        items: Array.from({ length: 5 }, (_, i) => ({
          position: 105 - pages * 5 + i,
          body: { kind: "answer", text: "답" },
        })),
        more: true,
      };
    }
    if (method === "agents.turn_changes") {
      expect(params.turn).toBe(turns ? String(turns) : undefined);
      return {
        previous: String(++turns),
        files: [{ path: "abc", steps: [{ change: { type: "edit" }, diff: "전체 내용" }] }],
        more: 0,
      };
    }
    return { items: [] };
  });
  const facts = await collect(client, { ...task, baseBranch: null });
  expect(pages).toBe(10);
  expect(turns).toBe(30);
  expect(facts.answers).toHaveLength(30);
  expect(facts.answers[0]?.position).toBe(104);
  expect(text(facts)).toContain("도구가 알린 것");
  expect(text(facts)).toContain("앞의 회차");
  expect(text(facts)).not.toContain("전체 내용");
});
test.each([false, true])("a mask in the goal lookahead is not counted (retained match: %s)", async (retained) => {
  const secret = "fixture-private";
  const goal = (retained ? secret : "") + "x".repeat(8300) + secret;
  const client = mock((_, { text }) => ({
    text: String(text).replaceAll(secret, "[REDACTED]"),
    count: String(text).split(secret).length - 1,
  }));
  const result = await maskHandover(
    client,
    { answers: [], goal, files: [], filesFrom: "git", checks: [], left: "" },
    [],
    "",
    () => true,
  );
  expect(result.text).toContain("(뒤를 줄임)");
  expect(result.count).toBe(Number(retained));
});
test("a long secret is masked before cutting and an oversized source is named and omitted", async () => {
  const secret = "private".repeat(2048);
  const client = mock((_, { text }) => {
    expect(new TextEncoder().encode(String(text)).length).toBeLessThanOrEqual(256 * 1024);
    return { text: String(text).replace(secret, "[REDACTED]"), count: Number(String(text).includes(secret)) };
  });
  const result = await maskHandover(
    client,
    { answers: [], goal: secret, files: [], filesFrom: "git", checks: [], left: "" },
    [],
    "비공개".repeat(30000),
    () => true,
  );
  expect(result.text).not.toMatch(/private|비공개/);
  expect(result.text).toContain("[REDACTED]");
  expect(result.text).toMatch(/남은 문제\n.*제외/);
});

test("omitted answers do not increase the displayed mask count", async () => {
  const answers = Array.from({ length: 7 }, (_, position) => ({
    position,
    text: position === 6 ? "secret" : "a".repeat(4096),
  }));
  const client = mock((_, { text }) => ({
    text: String(text).replace("secret", "[REDACTED]"),
    count: Number(String(text).includes("secret")),
  }));
  const result = await maskHandover(
    client,
    { answers, goal: "", files: [], filesFrom: "git", checks: [], left: "" },
    answers.map((a) => a.position),
    "",
    () => true,
  );
  expect(result.text).not.toContain("[REDACTED]");
  expect(result.count).toBe(0);
});
test("the combined decision limit is applied after individual secrets are masked", async () => {
  const secret = "the-private-value-crosses-the-total-budget";
  const answers = Array.from({ length: 6 }, (_, position) => ({ position, text: "a".repeat(4096) }));
  answers[5]!.text = "b".repeat(4050) + secret;
  const client = mock((_, { text }) => ({
    text: String(text).replace(secret, "[REDACTED]"),
    count: Number(String(text).includes(secret)),
  }));
  const result = await maskHandover(
    client,
    { answers, goal: "", files: [], filesFrom: "git", checks: [], left: "" },
    answers.map((a) => a.position),
    "",
    () => true,
  );
  expect(result.text).toContain("[REDACTED]");
  expect(result.text).not.toContain("the-private");
  expect(result.count).toBe(1);
});
test("the five parts fit in 64 KiB without a split character", () => {
  const long = "한😀".repeat(3000);
  const answers = Array.from({ length: 30 }, (_, position) => ({ position, text: long }));
  const files = Array.from({ length: 201 }, (_, i) => ({ path: "a".repeat(300) + i, change: "추가" }));
  const full = handoverText(
    { goal: long, answers, files, filesFrom: "git", checks: [], left: "" },
    answers.map((a) => a.position),
    long,
  );
  expect(new TextEncoder().encode(full).length).toBeLessThanOrEqual(65536);
  expect(full).not.toContain("�");
  expect(full).toContain("(뒤를 줄임)");
  expect(full).toMatch(/외 \d+개/);
  expect(full).toContain("남은 문제");
});

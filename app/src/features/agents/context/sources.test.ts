import type { RpcClient } from "../../../rpc/client";
import type { ContextBundle, ContextSource } from "../../../rpc/gen/rpc";
import { hashOf } from "../quotes/quote";
import { draftFrom, formatInstruction, parseContext, plainInstruction } from "./model";
import { asReference, reviewSources } from "./sources";

function api(content = "a\nselected\nprivate") {
  const call = vi.fn(async (method: string, q: { text?: string }) => {
    if (method === "secrets.mask")
      return { text: q.text!.replaceAll("fixture-token", "[가림]"), count: Number(q.text!.includes("fixture-token")) };
    if (method === "folders.open") return { id: "v" };
    if (method === "folders.read" || method === "notes.read") return { text: content, unreadable: null };
    if (method === "agents.timeline")
      return { items: [{ position: 4, body: { kind: "answer", text: content, questions: [] } }] };
    throw new Error("unavailable");
  });
  return { client: { call } as unknown as RpcClient, call };
}
const ref: ContextSource = {
  kind: "file",
  target: "a.ts",
  start: 2,
  end: 2,
  task: "worker",
  projectId: "a",
  revision: "unknown",
  excerpt: "selected",
};
test("a bundle transmits selected lines only, rechecks the folder and preserves a stale excerpt", async () => {
  const { client, call } = api();
  const file = await asReference(
    client,
    { source: { kind: "file", path: "a.ts", task: "worker", from: 2, to: 2 }, raw: "selected" },
    "a",
  );
  expect(file).toMatchObject({ ...ref, revision: await hashOf("selected") });
  expect((await reviewSources(client, [file]))[0]?.status).toBe("current");
  expect(call).toHaveBeenCalledWith("folders.read", { view: "v", path: "a.ts" }, expect.anything());
  const changed = await reviewSources(api("a\nupdated\nprivate").client, [file]);
  expect(changed[0]).toMatchObject({ source: { excerpt: "selected" }, status: "changed" });
  const prompt = formatInstruction("확인", { kind: "side", origin: "worker", sources: [file] });
  expect(plainInstruction(prompt)).toBe("확인");
  expect(prompt).toContain("selected");
  expect(prompt).toContain("a.ts");
  expect(prompt).not.toContain("private");
  expect(prompt).not.toContain("updated");
});
test("a newly masked value loses its hash and cannot be restored from a saved excerpt", async () => {
  const { client } = api();
  const masked = await reviewSources(client, [
    { ...ref, excerpt: "fixture-token", revision: await hashOf("fixture-token") },
  ]);
  expect(masked[0]).toMatchObject({
    redacted: true,
    status: "unknown",
    source: { excerpt: "[가림]", revision: "unknown" },
  });
  expect(JSON.stringify(masked)).not.toContain("fixture-token");
  await expect(reviewSources(client, [{ ...ref, target: "fixture-token" }])).rejects.toThrow();
});
test("unreadable secrets and new project scope never fall through to the original text", async () => {
  const { client, call } = api();
  call.mockRejectedValueOnce(new Error("locked"));
  await expect(reviewSources(client, [ref])).rejects.toThrow();
  expect(parseContext({ kind: "new", sources: [{ ...ref, target: "../out" }] })).toBeUndefined();
  expect(parseContext({ kind: "new", sources: [{ ...ref, start: 0 }] })).toBeUndefined();
  expect(parseContext({ kind: "side", origin: "a", sources: [ref], permissions: ["elevate"] })).toBeUndefined();
});
test("recipe reuse never carries completion, privileges, earlier requests or unselected materials", () => {
  const bundle: ContextBundle = {
    id: "saved",
    version: 8,
    name: "sample",
    projectId: "a",
    sources: [ref, { ...ref, excerpt: "PRIVATE" }],
    recipe: {
      profile: "p",
      instruction: "do it",
      workflowId: "verify",
      criteria: [{ label: "review", source: { kind: "review", reviewed: true } }],
    },
  };
  const draft = draftFrom({ projectId: "b", kind: "new", sources: [ref], recipe: bundle.recipe });
  expect(draft.prompt).toBe("do it");
  expect(draft.profile).toBe("p");
  expect(draft.criteria?.[0]?.source).toEqual({ kind: "review", reviewed: false });
  expect(draft.projectId).toBe("b");
  expect(draft.context?.workflowId).toBe("verify");
  expect(draft.context?.sources[0]?.projectId).toBe("a");
  expect(draft).not.toHaveProperty("chosen");
  expect(draft).not.toHaveProperty("sent");
  expect(draft).not.toHaveProperty("delegation");
  expect(JSON.stringify(draft)).not.toContain("PRIVATE");
});

test("an altered excerpt cannot pass by having the original range's hash", async () => {
  const { client, call } = api();
  const [row] = await reviewSources(client, [{ ...ref, revision: await hashOf("selected"), excerpt: "other" }]);
  expect(row?.status).toBe("unknown");
  expect(row?.source.revision).toBe("unknown");
  expect(call.mock.calls.some(([method]) => method === "folders.read")).toBe(false);
});
test("selected material is removed from initial and follow-up instructions, including partial and nested blocks", () => {
  const first = formatInstruction("", { kind: "new", sources: [ref] });
  const second = formatInstruction("", {
    kind: "new",
    sources: [{ ...ref, excerpt: first + "\n\n[참고 자료 1 끝]\n비공개" }],
  });
  expect(plainInstruction("기존 초안\n" + second + "\n나중에 쓴 지시")).toBe("기존 초안\n나중에 쓴 지시");
  expect(plainInstruction(first + "\n다음 지시\n" + second)).toBe("다음 지시");
  expect(plainInstruction(second + "다음 지시")).toBe("다음 지시");
  expect(plainInstruction("원래 지시\n" + second.slice(0, -1))).toBe("원래 지시");
  expect(plainInstruction(formatInstruction("", { kind: "side", origin: "a", sources: [ref] }))).toBe("");
  expect(plainInstruction("일반 지시\n[참고 자료 1 끝]\n새 지시")).toBe("일반 지시\n[참고 자료 1 끝]\n새 지시");
});
test("a recipe by itself cannot turn a side question or handover into an ordinary task", () => {
  for (const kind of ["side", "handover"]) expect(parseContext({ kind, origin: "a", sources: [] })).toBeUndefined();
  expect(parseContext({ kind: "new", sources: [] })).toBeDefined();
});
test("a complete answer includes question labels in both the excerpt and its fresh comparison", async () => {
  const { client, call } = api();
  const excerpt = "검토 결과\n추가 질문";
  const revision = await hashOf(excerpt);
  const fixture = call.getMockImplementation()!;
  call.mockImplementation(async (method, params) => {
    if (method === "agents.timeline")
      return {
        items: [
          {
            position: 4,
            turn: "t",
            body: { kind: "answer", text: "검토 결과", questions: [{ name: "extra", label: "추가 질문" }] },
          },
        ],
      } as never;
    return fixture(method, params);
  });
  const [row] = await reviewSources(client, [
    { kind: "answer", task: "one", target: "one", position: 4, turn: "t", start: 1, end: 2, excerpt, revision },
  ]);
  expect(row?.status).toBe("current");
});

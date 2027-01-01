import type { WorkflowDefinition } from "../../rpc/gen/rpc";
import { checkDraft, newDraft, templates } from "./graph";

function filled(definition: WorkflowDefinition) {
  for (const { action } of definition.steps) {
    if ("projectId" in action) action.projectId = "project";
    if (action.type === "agent") action.profile = "tool";
    if (action.type === "check" && !action.agentStep) action.definition = "test";
  }
  return definition;
}

test("the four starting points create independent, fillable graphs without starting anything", () => {
  expect(templates).toHaveLength(4);
  const ids = new Set<string>();
  for (const template of templates) {
    const draft = newDraft(template.id);
    ids.add(draft.id);
    expect(draft.version).toBe(0);
    expect(checkDraft(draft)).toBeTruthy();
    expect(checkDraft(filled(draft))).toBeNull();
    expect(checkDraft(newDraft(template.id))).toBeTruthy();
  }
  expect(ids.size).toBe(4);
});

test("only task creation labels must also fit the actual agent title", () => {
  const draft = filled(newDraft("projects"));
  const agent = draft.steps.find((step) => step.action.type === "agent");
  const check = draft.steps.find((step) => step.action.type === "check");
  if (!agent || !check) throw new Error("expected project template");
  check.label = "c".repeat(150);
  agent.label = "a".repeat(120);
  expect(checkDraft(draft)).toBeNull();
  agent.label += "b";
  expect(checkDraft(draft)).toContain("120");
  agent.label = "a".repeat(119) + "🧰";
  expect(checkDraft(draft)).toBeNull();
  agent.label += "b";
  expect(checkDraft(draft)).toContain("120");
});

test("integration review follows checks for both owned project checkouts", () => {
  const graph = filled(newDraft("projects"));
  const checks = graph.steps.filter((step) => step.action.type === "check");
  expect(checks.map((step) => step.action.type === "check" && step.action.agentStep)).toEqual(["server", "client"]);
  expect(graph.steps.find((step) => step.action.type === "confirm")?.needs).toEqual(
    checks.map((step) => ({ step: step.id, on: "settled" })),
  );
  expect(checkDraft(graph)).toBeNull();
});

test("both parallel alternatives use separate worktrees and the approval chain checks the implementation", () => {
  const parallel = newDraft("parallel");
  const agents = parallel.steps.filter(({ action }) => action.type === "agent");
  expect(agents).toHaveLength(2);
  for (const { action } of agents) expect(action.type === "agent" && action.baseBranch).toBeTruthy();
  const review = newDraft("review");
  const check = review.steps.find(({ action }) => action.type === "check")!;
  expect(check.action).toMatchObject({ agentStep: review.steps[0]!.id, definition: "[agent] test" });
  expect(review.steps.some(({ action }) => action.type === "confirm")).toBe(true);
  expect(newDraft("repair").steps.some(({ needs }) => needs.some(({ on }) => on === "failure"))).toBe(true);
});

test("cycles, hidden instructions, invalid sharing and UTF-8 limits block a save", () => {
  const draft = filled(newDraft("review"));
  const first = draft.steps[0]!;
  first.needs = [{ step: draft.steps.at(-1)!.id, on: "settled" }];
  expect(checkDraft(draft)).toMatch(/순환/);
  first.needs = [];
  const action = first.action;
  if (action.type !== "agent") throw new Error("missing agent");
  action.share = ["not-a-prerequisite"];
  expect(checkDraft(draft)).toBeTruthy();
  action.share = [];
  for (const instruction of ["  /start", "before\u202eafter", "가".repeat(5500), "one\ttwo", "a\r\nb"]) {
    action.instruction = instruction;
    expect(checkDraft(draft)).toBeTruthy();
  }
  action.instruction = "수정하세요.";
  expect(checkDraft(draft)).toBeNull();
  first.label = "가".repeat(67);
  expect(checkDraft(draft)).toBeTruthy();
});

test("follow-ups accept LF only, while a confirmation can contain a tab", () => {
  const draft = newDraft();
  draft.name = "고정 입력";
  draft.steps = [
    {
      id: "send",
      label: "이어서",
      needs: [],
      action: { type: "followUp", task: "owned", instruction: "one\ntwo", share: [] },
    },
    {
      id: "gate",
      label: "확인",
      needs: [{ step: "send", on: "success" }],
      action: { type: "confirm", question: "하나\t둘" },
    },
  ];
  expect(checkDraft(draft)).toBeNull();
  const send = draft.steps[0]!.action;
  if (send.type !== "followUp") throw new Error("missing follow-up");
  for (const instruction of ["a\rb", "a\tb", "a\r\nb"]) {
    send.instruction = instruction;
    expect(checkDraft(draft)).toMatch(/LF/);
  }
});

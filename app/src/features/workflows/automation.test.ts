import type { AutomationTrigger } from "../../rpc/gen/rpc";
import { automationRequest, blankAutomation, localInput, selectableSteps, syntheticRun } from "./automation";
import { snapshot } from "./fixtures";

const now = new Date(2027, 0, 1, 14, 10, 0).getTime();
const soon = localInput(now + 60_000);

test("a direct time trigger requires an explicit future moment and one fixed instruction", () => {
  const empty = blankAutomation("owned");
  expect(empty.instruction).toBe("");
  expect(empty.notBefore).toBe("");
  expect(empty.allowTransfer).toBe(false);
  const draft = { ...empty, instruction: "확인해 주세요." };
  for (const notBefore of ["", "bad", localInput(now), localInput(now - 60_000), localInput(now + 86_400_000)]) {
    expect(automationRequest({ ...draft, notBefore }, undefined, now).request).toBeUndefined();
  }
  const result = automationRequest({ ...draft, notBefore: soon }, undefined, now).request!;
  expect(result).toMatchObject({
    notBeforeMs: now + 60_000,
    maxCalls: 1,
    allowTransfer: false,
    scope: { type: "task", task: "owned", instruction: draft.instruction, trigger: { type: "atTime" } },
  });
  expect(result.expiresMs).toBeGreaterThan(result.notBeforeMs!);
  expect(result.expiresMs - now).toBeLessThanOrEqual(86_400_000);
  for (const instruction of ["  ", "  /clear", "a\tb", "a\rb", "가".repeat(6000)]) {
    expect(automationRequest({ ...draft, instruction, notBefore: soon }, undefined, now).request).toBeUndefined();
  }
});

test("observation triggers are distinct from a clock gate, never allow self-triggering", () => {
  const draft = { ...blankAutomation("owned"), instruction: "정리해 주세요." };
  const triggers: AutomationTrigger[] = [
    { type: "check", runId: "run", success: false },
    { type: "check", runId: "run", success: true },
    { type: "prerequisite", task: "other" },
    { type: "delegation", child: "child" },
    { type: "usageReset" },
  ];
  for (const trigger of triggers) {
    const result = automationRequest({ ...draft, trigger }, undefined, now).request;
    expect(result).toMatchObject({ notBeforeMs: null, scope: { trigger } });
  }
  for (const trigger of [
    { type: "prerequisite", task: "owned" },
    { type: "delegation", child: "owned" },
  ] as const)
    expect(automationRequest({ ...draft, trigger }, undefined, now).request).toBeUndefined();
});

test("a workflow selects only live effects and never borrows approval or sharing from a template", () => {
  const run = snapshot();
  const empty = blankAutomation();
  expect(empty.steps).toEqual([]);
  expect(selectableSteps(run)).toEqual([]);
  run.definition.steps.push({
    id: "effect",
    label: "점검",
    needs: [{ step: "gate", on: "success" }],
    action: { type: "followUp", task: "owned", instruction: "확인", share: ["gate"] },
  });
  run.steps.push({ ...run.steps[0]!, step: "effect", state: "pending" });
  run.bindings.push({ ...run.bindings[0]!, step: "effect" });
  const selected = { ...empty, steps: ["effect"] };
  expect(automationRequest(selected, run, now).request).toBeUndefined();
  const allowed = { ...selected, allowTransfer: true };
  expect(automationRequest(allowed, run, now).request).toMatchObject({
    maxCalls: 3,
    allowTransfer: true,
    scope: { type: "workflow", run: run.id, change: run.change, steps: ["effect"] },
  });
  for (const patch of [{ maxCalls: 0 }, { maxCalls: 4 }, { minutes: 1441 }, { steps: ["gate"] }])
    expect(automationRequest({ ...allowed, ...patch }, run, now).request).toBeUndefined();
  run.steps[1]!.state = "unconfirmed";
  expect(selectableSteps(run)).toEqual([]);
  run.steps[1]!.state = "awaiting";
  run.state = "paused";
  expect(selectableSteps(run)).toEqual([]);
});

test("direct synthetic runs never offer a manual workflow start during grant lookup", () => {
  const run = snapshot();
  expect(syntheticRun(run)).toBe(false);
  run.definition.id = run.id;
  run.definition.version = 1;
  run.definition.steps[0] = {
    id: "follow",
    label: "후속 지시",
    needs: [],
    action: { type: "followUp", task: "owned", instruction: "확인", share: [] },
  };
  expect(syntheticRun(run)).toBe(true);
  expect(selectableSteps(run)).toEqual([]);
});

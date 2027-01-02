import type { WorkflowAction, WorkflowDefinition, WorkflowStep, WorkflowWhen } from "../../rpc/gen/rpc";

export const agentTest = "[agent] test";
export const kinds = {
  agent: "새 에이전트 작업",
  followUp: "이어서 지시",
  check: "검사",
  wait: "결과 기다리기",
  branch: "결과에 따라 나누기",
  parallel: "나란히 진행",
  confirm: "사용자 확인",
  record: "노트 초안",
} satisfies Record<WorkflowAction["type"], string>;

export const conditions = {
  success: "성공",
  failure: "실패",
  unknown: "결과 알 수 없음",
  settled: "성공·실패·결과 알 수 없음",
} satisfies Record<WorkflowWhen, string>;

export const templates = [
  {
    id: "projects",
    name: "여러 프로젝트 연동",
    hint: "서버와 화면을 따로 변경하고 각각 검사한 뒤 연동 결과를 검토합니다.",
  },
  { id: "parallel", name: "두 방식 비교", hint: "같은 기준 브랜치로 작업 폴더를 따로 만들어 두 방법을 비교합니다." },
  {
    id: "review",
    name: "구현과 검토",
    hint: "같은 프로젝트 폴더에서 구현, 검사, 다른 도구의 검토와 사용자 확인을 거칩니다.",
  },
  { id: "repair", name: "검사 실패 대응", hint: "검사가 실패할 때만 원인을 찾고 수정한 뒤 다시 검사합니다." },
] as const;
export type Template = (typeof templates)[number]["id"];

function agent(instruction = "", baseBranch: string | null = null): WorkflowAction {
  return { type: "agent", projectId: "", baseBranch, profile: "", instruction, share: [] };
}

export function emptyAction(type: WorkflowAction["type"]): WorkflowAction {
  switch (type) {
    case "agent":
      return agent();
    case "followUp":
      return { type, task: "", instruction: "", share: [] };
    case "check":
      return { type, projectId: "", definition: "", agentStep: null };
    case "wait":
      return { type, target: { type: "task", id: "" } };
    case "branch":
      return { type, source: "" };
    case "parallel":
      return { type };
    case "confirm":
      return { type, question: "" };
    case "record":
      return { type, share: [] };
  }
}

function steps(template?: Template): WorkflowStep[] {
  const after = (step: string, on: WorkflowWhen = "success") => ({ step, on });
  switch (template) {
    case "projects":
      return [
        {
          id: "server",
          label: "서버",
          needs: [],
          action: agent("서버 쪽 변경을 구현하고 호환성에 영향을 주는 부분을 알려 주세요."),
        },
        {
          id: "client",
          label: "화면",
          needs: [],
          action: agent("확정된 연동 규격에 맞춰 화면을 수정하고 결과를 확인하세요."),
        },
        {
          id: "serverCheck",
          label: "서버 검사",
          needs: [after("server")],
          action: { type: "check", projectId: "", agentStep: "server", definition: agentTest },
        },
        {
          id: "clientCheck",
          label: "화면 검사",
          needs: [after("client")],
          action: { type: "check", projectId: "", agentStep: "client", definition: agentTest },
        },
        {
          id: "integration",
          label: "통합 검토",
          needs: [after("serverCheck", "settled"), after("clientCheck", "settled")],
          action: { type: "confirm", question: "양쪽 검사와 데이터 형식, 오류 응답까지 함께 확인했나요?" },
        },
        {
          id: "summary",
          label: "연동 기록",
          needs: [after("integration", "settled")],
          action: { type: "record", share: ["server", "client", "serverCheck", "clientCheck", "integration"] },
        },
      ];
    case "parallel":
      return [
        { id: "pair", label: "두 방식으로 시작", needs: [], action: { type: "parallel" } },
        {
          id: "small",
          label: "최소 변경",
          needs: [after("pair")],
          action: agent("기존 구조를 유지하면서 가장 작은 변경으로 구현하세요.", "main"),
        },
        {
          id: "rework",
          label: "구조 개선",
          needs: [after("pair")],
          action: agent("유지보수를 고려해 구조를 개선하는 방식으로 구현하세요.", "main"),
        },
        {
          id: "choose",
          label: "결과 비교",
          needs: [after("small", "settled"), after("rework", "settled")],
          action: { type: "confirm", question: "두 작업의 실제 변경과 검사 결과를 확인했나요?" },
        },
      ];
    case "review":
      return [
        {
          id: "implement",
          label: "구현",
          needs: [],
          action: agent("요청한 변경을 구현하고 확인할 내용을 정리하세요."),
        },
        {
          id: "check",
          label: "구현 검사",
          needs: [after("implement")],
          action: { type: "check", projectId: "", agentStep: "implement", definition: agentTest },
        },
        {
          id: "review",
          label: "검토",
          needs: [after("check")],
          action: agent("현재 프로젝트 폴더의 변경을 검토해 회귀 위험을 알려 주세요. 파일은 바꾸지 마세요."),
        },
        {
          id: "accept",
          label: "최종 확인",
          needs: [after("review")],
          action: { type: "confirm", question: "검사와 검토 결과를 확인했고 변경을 받아들일까요?" },
        },
      ];
    case "repair":
      return [
        { id: "first", label: "처음 검사", needs: [], action: emptyAction("check") },
        {
          id: "outcome",
          label: "검사 결과",
          needs: [after("first", "settled")],
          action: { type: "branch", source: "first" },
        },
        {
          id: "diagnose",
          label: "실패 원인 분석",
          needs: [after("outcome", "failure")],
          action: agent("프로젝트의 검사 실패 원인을 분석하고 수정 방향을 알려 주세요. 파일은 바꾸지 마세요."),
        },
        {
          id: "repair",
          label: "수정",
          needs: [after("diagnose")],
          action: agent("확인한 검사 실패 원인을 해결하는 범위에서만 수정하세요."),
        },
        { id: "verify", label: "다시 검사", needs: [after("repair")], action: emptyAction("check") },
      ];
    default:
      return [];
  }
}

export function newDraft(template?: Template): WorkflowDefinition {
  return {
    id: crypto.randomUUID(),
    version: 0,
    name: templates.find((t) => t.id === template)?.name ?? "",
    steps: steps(template),
  };
}

// A copy is a fresh definition. No approvals, bindings, runs or delivery receipts are inherited.
export const fork = ({ name, steps }: WorkflowDefinition): WorkflowDefinition => ({
  id: crypto.randomUUID(),
  version: 0,
  name,
  steps,
});

export function addStep(steps: WorkflowStep[], type: WorkflowAction["type"]): WorkflowStep {
  let index = 1;
  while (steps.some(({ id }) => id === "s" + index)) index++;
  // Adding a step never opts into sharing, and does not create a second independent execution by default.
  const last = steps.at(-1);
  if (last && type === "branch") {
    return {
      id: "s" + index,
      label: kinds[type],
      needs: [{ step: last.id, on: "settled" }],
      action: { type, source: last.id },
    };
  }
  return {
    id: "s" + index,
    label: kinds[type],
    needs: last ? [{ step: last.id, on: "success" }] : [],
    action: emptyAction(type),
  };
}

// A step needs every incoming condition. A branch forwards the same outcome, including
// through other branches. Keep the stricter condition when two paths agree.
export function prerequisites(steps: WorkflowStep[], current: WorkflowStep) {
  const path = new Map<string, WorkflowWhen>();
  const expanded = new Set<string>();
  const active = new Set<string>();
  let issue: string | null = null;
  function visit(node: WorkflowStep) {
    if (active.has(node.id)) {
      issue = "단계가 서로를 기다리는 순환이 있습니다.";
      return;
    }
    if (expanded.has(node.id)) return;
    active.add(node.id);
    for (const edge of node.needs) {
      let parent = steps.find((s) => s.id === edge.step);
      if (!parent) {
        issue = "사라진 앞 단계를 다시 선택하세요.";
        continue;
      }
      visit(parent);
      const seen = new Set<string>();
      while (parent && !seen.has(parent.id)) {
        seen.add(parent.id);
        const old = path.get(parent.id);
        if (!old || old === "settled") path.set(parent.id, edge.on);
        else if (edge.on !== "settled" && edge.on !== old) issue ??= "같은 단계에 서로 어긋나는 결과를 요구합니다.";
        if (parent.action.type !== "branch") break;
        const source: string = parent.action.source;
        parent = steps.find((s) => s.id === source);
      }
    }
    active.delete(node.id);
    expanded.add(node.id);
  }
  visit(current);
  return { path, issue };
}

const size = (text: string) => new TextEncoder().encode(text).length;
const hidden = /[\p{Cc}\p{Cf}\p{Cs}\u034f\u115f\u1160\u2028\u2029\u2065\u3164\uffa0]/u;
const valid = (value: string, limit: number, block = false) =>
  !!value.trim() && size(value) <= limit && !hidden.test(block ? value.replace(/[\r\n\t]/gu, "") : value);
export const opaque = (id: string) => valid(id, 128) && id !== "." && id !== ".." && /^[\p{L}\p{N}_.:-]+$/u.test(id);
export const validInstruction = (value: string) =>
  valid(value, 16 * 1024, true) && !/[\r\t]/u.test(value) && !value.trimStart().startsWith("/");

function branch(value: string) {
  return (
    valid(value, 256) &&
    !value.startsWith("-") &&
    !value.endsWith(".") &&
    value !== "@" &&
    !value.includes("..") &&
    !value.includes("@{") &&
    !/[\s~^:?*\[\\]/u.test(value) &&
    value.split("/").every((part) => part && !part.startsWith(".") && !part.endsWith(".lock"))
  );
}

function checkAction(steps: WorkflowStep[], step: WorkflowStep, path: Map<string, WorkflowWhen>, targets: Set<string>) {
  const a = step.action;
  if ("projectId" in a && !valid(a.projectId, 256)) return "프로젝트를 선택하세요.";
  if ("instruction" in a && !validInstruction(a.instruction))
    return "첫머리의 /, 탭과 보이지 않는 문자를 빼고 지시를 입력하세요. 줄바꿈은 LF만, 전체는 16 KiB까지 가능합니다.";
  if (
    "share" in a &&
    (a.share.length > 8 || new Set(a.share).size !== a.share.length || a.share.some((id) => !path.has(id)))
  )
    return "앞 단계에서 전달할 결과를 8개까지 선택하세요.";
  switch (a.type) {
    case "agent":
      if ([...step.label].length > 120) return "새 작업의 제목으로 쓸 단계 이름을 120자까지 입력하세요.";
      if (!valid(a.profile, 256)) return "대화로 쓸 도구를 선택하세요.";
      if (a.baseBranch !== null && !branch(a.baseBranch)) return "기준 브랜치 이름을 확인하세요.";
      break;
    case "followUp":
      if (!opaque(a.task)) return "이어서 지시할 대화를 선택하세요.";
      if (targets.has(a.task)) return "같은 대화에 두 번 지시할 수 없습니다.";
      targets.add(a.task);
      break;
    case "check": {
      if (
        !valid(a.definition, 128) ||
        a.definition.trimStart().startsWith("/") ||
        (a.definition === agentTest) !== (a.agentStep !== null)
      )
        return "검사할 작업을 선택하세요.";
      if (a.agentStep !== null) {
        const source = steps.find((s) => s.id === a.agentStep)?.action;
        if (source?.type !== "agent" || source.projectId !== a.projectId || path.get(a.agentStep) !== "success")
          return "같은 프로젝트에서 성공한 앞 단계의 에이전트 작업을 선택하세요.";
      }
      break;
    }
    case "branch":
      if (!a.source || step.needs.length !== 1 || step.needs[0]?.step !== a.source || step.needs[0].on !== "settled")
        return "결과를 전할 단계 하나를 선택하세요.";
      break;
    case "wait":
      if (!opaque(a.target.id)) return "기다릴 작업이나 실행의 ID를 확인하세요.";
      break;
    case "confirm":
      if (!valid(a.question, 2048, true)) return "보이지 않는 문자 없이 확인 질문을 2 KiB까지 입력하세요.";
      break;
    case "record":
      if (!a.share.length) return "노트 초안에 담을 앞 단계의 결과를 선택하세요.";
      break;
  }
  return null;
}

export function checkDraft(draft: WorkflowDefinition): string | null {
  if (!valid(draft.name, 200)) return "보이지 않는 문자 없이 워크플로 이름을 200바이트까지 입력하세요.";
  if (!draft.steps.length || draft.steps.length > 32) return "단계를 1~32개 구성하세요.";
  if (size(JSON.stringify(draft)) > 128 * 1024) return "이름과 지시를 포함해 전체 크기를 128 KiB까지 줄이세요.";
  const keys = new Set<string>();
  const targets = new Set<string>();
  for (const [i, step] of draft.steps.entries()) {
    if (!/^[a-zA-Z0-9_-]{1,64}$/u.test(step.id) || keys.has(step.id)) return "단계 ID를 확인하세요.";
    keys.add(step.id);
    if (!valid(step.label, 200)) return i + 1 + "단계 이름을 보이지 않는 문자 없이 200바이트까지 입력하세요.";
    if (new Set(step.needs.map((e) => e.step)).size !== step.needs.length)
      return "같은 단계를 두 번 기다릴 수 없습니다.";
    const { path, issue } = prerequisites(draft.steps, step);
    const error = issue ?? checkAction(draft.steps, step, path, targets);
    if (error) return i + 1 + "단계 · " + error;
  }
  return null;
}

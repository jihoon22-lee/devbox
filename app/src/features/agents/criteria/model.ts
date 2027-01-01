import type { CompletionCriterion, CriterionSource } from "../../../rpc/gen/rpc";

export const limit = 32;
export const sources: Record<CriterionSource["kind"], string> = {
  manual: "직접 확인",
  check: "검사",
  review: "검토",
  result: "작업 결과",
};

export function initialSource(kind: CriterionSource["kind"]): CriterionSource {
  switch (kind) {
    case "manual":
      return { kind, checked: false };
    case "review":
      return { kind, reviewed: false };
    case "check":
      return { kind, definition: "[agent] test" };
    case "result":
      return { kind, task: "" };
  }
}

// A saved draft or a recipe describes what to verify. No previous confirmation travels with it.
export function forNewTask(items: unknown): CompletionCriterion[] | undefined {
  if (!Array.isArray(items) || items.length > limit) return;
  const rows: CompletionCriterion[] = [];
  for (const item of items) {
    if (typeof item?.label !== "string") return;
    const source = item.source;
    switch (source?.kind) {
      case "manual":
      case "review":
        rows.push({ label: item.label, source: initialSource(source.kind) });
        break;
      case "check":
        if (typeof source.definition !== "string") return;
        rows.push({ label: item.label, source: { kind: "check", definition: source.definition } });
        break;
      case "result":
        if (typeof source.task !== "string") return;
        rows.push({ label: item.label, source: { kind: "result", task: source.task } });
        break;
      default:
        return;
    }
  }
  return rows;
}

function valid(text: string, bytes: number) {
  return text.trim() && !/[\x00-\x1f\x7f-\x9f]/.test(text) && new TextEncoder().encode(text).length <= bytes;
}

export function criteriaProblem(items: CompletionCriterion[] = []) {
  if (items.length > limit) return `완료 조건은 ${limit}개까지 적을 수 있습니다.`;
  for (const [i, { label, source }] of items.entries()) {
    if (!valid(label, 1024)) return `${i + 1}번 조건을 한 줄로 적어 주세요. 최대 1,024바이트입니다.`;
    if (source.kind === "check" && !valid(source.definition, 128))
      return `${i + 1}번 검사 정의 ID를 적어 주세요. 최대 128바이트입니다.`;
    if (source.kind === "result" && !valid(source.task, 256))
      return `${i + 1}번 결과를 받을 작업 ID를 적어 주세요. 최대 256바이트입니다.`;
  }
}

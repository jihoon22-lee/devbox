import type { CellIssue, DefinitionProblem, FieldType, RowProblem } from "../../../rpc/gen/rpc";
import { definitionText } from "../../../rpc/knowledgeMessages";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";

export const shortTitle = (text: string) => Array.from(text).slice(0, 1000).join("");
const invalid: Record<FieldType, string> = {
  text: "한 줄의 글이 아닙니다.",
  url: "주소 하나가 아닙니다.",
  number: "숫자가 아닙니다.",
  date: "날짜(YYYY-MM-DD)가 아닙니다.",
  checkbox: "true 또는 false가 아닙니다.",
  select: "선택지 하나가 아닙니다.",
  status: "선택지 하나가 아닙니다.",
  multi: "선택지 목록이 아닙니다.",
};
export function cellReason(issue: CellIssue, type: FieldType): string {
  switch (issue.kind) {
    case "unread":
      return `여기서 고칠 수 없는 모양입니다(${issue.line}번째 줄).`;
    case "invalid":
      return invalid[type];
    case "long":
      return "1,000자를 넘어 앞부분만 보입니다.";
    case "unknown":
      return "정의에 없는 선택지입니다.";
  }
}
export function rowReason(problem: RowProblem, path: string): string {
  switch (problem.kind) {
    case "twice":
      return `\`${visible(problem.key)}\` 속성이 두 번 있습니다(${problem.first}, ${problem.second}번째 줄).`;
    case "uncertain":
      return `속성 이름을 확인할 수 없습니다(${problem.line}번째 줄).`;
    case "bad_row_id":
      return "행 ID에 쓸 수 없는 글자가 있습니다.";
    case "same_id":
      return (
        "같은 행 ID를 쓰는 노트가 또 있습니다: " +
        problem.paths
          .filter((p) => p !== path)
          .map(visible)
          .join(", ")
      );
  }
}
export function definitionReason(problem: DefinitionProblem, id: string | null): string {
  if (problem.kind === "same_id")
    return `같은 ID의 데이터베이스가 또 있습니다: ${visible(id ?? "")}. 아래 페이지 가운데 하나를 지우거나 ID를 바꿔 주세요.`;
  return visible(definitionText(problem));
}

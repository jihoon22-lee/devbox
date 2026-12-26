import type { CellIssue, DefinitionProblem, FieldType, ProblemKind, RowProblem } from "../../../rpc/gen/rpc";
import { cellReason, definitionReason, rowReason } from "./texts";

test("every cell and row issue has a reason", () => {
  const cases: Record<CellIssue["kind"], [CellIssue, string]> = {
    unread: [{ kind: "unread", line: 7, raw: "x" }, "여기서 고칠 수 없는 모양입니다(7번째 줄)."],
    invalid: [{ kind: "invalid" }, "날짜(YYYY-MM-DD)가 아닙니다."],
    long: [{ kind: "long" }, "1,000자를 넘어 앞부분만 보입니다."],
    unknown: [{ kind: "unknown", items: ["x"], suggest: null }, "정의에 없는 선택지입니다."],
  };
  for (const [issue, message] of Object.values(cases)) expect(cellReason(issue, "date")).toBe(message);
  const fields: Record<FieldType, string> = {
    date: "날짜",
    number: "숫자",
    checkbox: "true",
    select: "선택지",
    multi: "선택지",
    status: "선택지",
    text: "글",
    url: "주소",
  };
  for (const [type, word] of Object.entries(fields))
    expect(cellReason({ kind: "invalid" }, type as FieldType)).toContain(word);
  const rows: Record<RowProblem["kind"], [RowProblem, string]> = {
    twice: [{ kind: "twice", key: "status", first: 3, second: 7 }, "`status` 속성이 두 번 있습니다(3, 7번째 줄)."],
    uncertain: [{ kind: "uncertain", line: 5 }, "속성 이름을 확인할 수 없습니다(5번째 줄)."],
    bad_row_id: [{ kind: "bad_row_id" }, "행 ID에 쓸 수 없는 글자가 있습니다."],
    same_id: [
      { kind: "same_id", paths: ["a.md", "운영/점검 2.md"] },
      "같은 행 ID를 쓰는 노트가 또 있습니다: 운영/점검 2.md",
    ],
  };
  for (const [problem, message] of Object.values(rows)) expect(rowReason(problem, "a.md")).toBe(message);
});
test("all definition problems have a sentence, and duplicate IDs have the next step", () => {
  const words: Record<ProblemKind, string> = {
    open_fence: "닫히지",
    two_blocks: "둘 이상",
    bad_json: "JSON",
    repeated: "두 번",
    unknown_version: "업데이트",
    unknown_type: "모르는 종류",
    wrong_shape: "모양",
    bad_name: "쓸 수 없는",
    unknown_name: "없는 속성",
    limit: "한도",
    same_id: "같은 ID의 데이터베이스가 또 있습니다: ops. 아래 페이지 가운데 하나를 지우거나 ID를 바꿔 주세요.",
  };
  for (const [kind, word] of Object.entries(words)) {
    const problem: DefinitionProblem = { kind: kind as ProblemKind, paths: [], found: "x\u202E", line: 3 };
    const reason = definitionReason(problem, "ops");
    expect(reason).toContain(word);
    expect(reason).not.toContain("\u202E");
  }
});

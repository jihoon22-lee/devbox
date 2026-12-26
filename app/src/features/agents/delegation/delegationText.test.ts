import { readFileSync } from "node:fs";
import { recheckText } from "./delegationText";

test("the five recheck reasons and the words of the dialog", () => {
  expect((["profile", "folder", "settings", "project", "permission"] as const).map(recheckText)).toEqual([
    "도구 프로필이 바뀌었습니다",
    "폴더가 바뀌었습니다",
    "폴더의 도구 설정이 바뀌었습니다",
    "프로젝트나 기준 브랜치를 쓸 수 없습니다",
    "이 권한을 지금은 쓸 수 없습니다",
  ]);
  for (const file of ["delegationText.ts", "DelegationDialog.tsx", "PairForm.tsx", "PairList.tsx"]) {
    expect(readFileSync("src/features/agents/delegation/" + file, "utf8")).not.toMatch(/고르|오케스트레이션/);
  }
  const glossary = readFileSync("../docs/ui-terms.md", "utf8");
  expect(glossary).toMatch(/\| 작업 위임 \|.*오케스트레이션/);
  expect(glossary).toContain("| 맡길 대상 |");
});

import type { Recheck, Rights, TaskRef } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";

const reasons: Record<Recheck, string> = {
  profile: "도구 프로필이 바뀌었습니다",
  folder: "폴더가 바뀌었습니다",
  settings: "폴더의 도구 설정이 바뀌었습니다",
  project: "프로젝트나 기준 브랜치를 쓸 수 없습니다",
  permission: "이 권한을 지금은 쓸 수 없습니다",
};
export function recheckText(why: Recheck): string {
  return reasons[why];
}

export const stepText: Record<Rights, string> = {
  reads: "읽기만 스스로 하고 나머지는 묻습니다",
  edits: "작업 폴더 안에서는 묻지 않고 고칩니다",
  all: "묻지 않고 모두 실행합니다",
};
export function workersText(others: TaskRef[]) {
  const title =
    others.length > 3
      ? shown(others[0]!.title) + " 외 " + (others.length - 1) + "개"
      : others.map((t) => shown(t.title)).join(", ");
  return title + " 작업도 이 폴더를 씁니다. 체크하지 않으면 그 작업이 실행 중일 때는 시작하지 않습니다.";
}
export const delegationState = (on: boolean) => "작업 위임: " + (on ? "켜짐" : "꺼짐");
export const wider = "이 대화보다 넓은 권한이라 선택할 수 없습니다";

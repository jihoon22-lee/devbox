import type { Messages } from "./messageDetail";

export const WORK_MESSAGES: Messages<"workflows" | "workspaces"> = {
  "workflows.changed": { title: "정의, 실행 상태 또는 대상이 달라졌습니다.", action: "다시 확인하세요." },
  "workflows.not_found": { title: "저장한 워크플로나 실행 기록을 찾을 수 없습니다." },
  "workflows.invalid_input": { title: "단계의 입력, 앞 단계 조건과 결과 전달 범위를 확인하세요." },
  "workflows.cycle": { title: "서로를 기다리는 단계가 있습니다.", action: "앞 단계 조건을 바꾸세요." },
  "workflows.busy": { title: "진행 중인 요청이 있습니다.", action: "실행 기록에서 진행 상황을 확인하세요." },
  "workflows.limit": { title: "워크플로, 단계 또는 입력 크기가 한도를 넘었습니다." },
  "workflows.not_ready": { title: "프로젝트와 도구, 작업 상태, 검사 설정과 권한을 확인하고 다시 시도하세요." },
  "workflows.sensitive": {
    title: "비밀 값을 확인할 수 없거나 입력에 비밀이 있습니다.",
    action: "비밀 저장소를 열고 입력을 확인하세요.",
  },
  "workflows.unconfirmed": {
    title: "처리 여부를 확인하지 못했습니다.",
    action: "자동으로 다시 보내지 않습니다. 다시 요청하기 전에 실행 기록을 확인하세요.",
  },
  "workspaces.changed": { title: "공간이나 실행 대상이 바뀌었습니다.", action: "다시 확인하세요." },
  "workspaces.not_found": { title: "공간을 찾을 수 없습니다.", action: "목록을 다시 확인하세요." },
  "workspaces.busy": { title: "다른 요청을 처리하고 있습니다.", action: "잠시 뒤 다시 확인하세요." },
  "workspaces.invalid_input": { title: "공간 이름, 계획, 프로젝트와 기준 브랜치를 확인하세요." },
  "workspaces.not_ready": { title: "선택한 프로젝트를 아직 준비할 수 없습니다.", action: "상태를 다시 확인하세요." },
  "workspaces.unsafe_member": { title: "소유 프로젝트와 작업 폴더를 확인할 수 없습니다." },
  "workspaces.limit": { title: "작업 공간이나 항목 수 제한을 넘었습니다." },
};

import { messageFor } from "./messages";

test("delegation settings explain the refusal and name the affected target", () => {
  expect(messageFor("agents.delegation_unavailable", { tool: "Pi" }).title).toBe(
    "Pi에서는 작업 위임을 쓸 수 없습니다.",
  );
  expect(messageFor("agents.delegation_changed").title).toBe(
    "다른 창에서 작업 위임 설정을 바꿨습니다. 바뀐 설정을 보고 다시 저장하세요.",
  );
  expect(messageFor("agents.delegation_empty").title).toBe("맡길 대상을 하나 이상 더하세요.");
  expect(messageFor("agents.delegation_child").title).toBe("맡은 작업은 다시 작업을 맡길 수 없습니다.");
  expect(messageFor("agents.delegation_step").title).toBe("작업 위임을 켜려면 이 대화의 권한을 먼저 선택하세요.");
  const reasons = {
    wider: "이 대화보다 넓은 권한입니다",
    permission: "이 권한을 지금은 쓸 수 없습니다",
    shared: "이 대화도 이 폴더에서 작업합니다. 함께 바꿔도 되는지 확인하세요.",
    changed: "값이 바뀌었습니다. 다시 확인하세요.",
    settings: "폴더의 도구 설정 파일이 너무 크거나 읽을 수 없어 맡길 수 없습니다",
    profile: "도구 프로필이 바뀌었습니다",
    launcher: "도구의 실제 실행 파일을 확인할 수 없습니다. 도구를 직접 실행하는 프로필을 선택하세요.",
    askEveryTime: "열 때마다 확인해야 하는 도구 설정이 있어 자동으로 작업을 맡길 수 없습니다.",
    project: "프로젝트나 기준 브랜치를 쓸 수 없습니다",
  };
  for (const [why, reason] of Object.entries(reasons)) {
    const text = messageFor("agents.pair_invalid", { name: "검토", why }).title;
    expect(text).toContain("검토");
    expect(text).toContain(reason);
  }
});

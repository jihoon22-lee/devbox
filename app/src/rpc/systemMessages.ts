import { configFile, field, type Messages, path, restart } from "./messageDetail";

type Domain = "runtime" | "observe" | "activity" | "debug" | "system" | "tools" | "windows";
/** Messages for runs, observation, activity, diagnostics and the environment. */
export const SYSTEM_MESSAGES: Messages<Domain> = {
  "tools.support_failed": {
    title: "지원 번들을 만들지 못했습니다.",
    action: "로그·설정 경로와 저장 공간을 확인해 주세요.",
  },
  "tools.support_too_large": { title: "지원 번들이 안전한 크기 제한을 초과했습니다." },
  "tools.invalid_input": { title: "환경 점검 항목을 확인해 주세요." },
  "runtime.secret_missing": {
    title: "실행에 필요한 비밀 값이 없습니다.",
    action: "설정에서 필요한 비밀 값을 입력해 주세요.",
  },
  "debug.unsupported": {
    title: "시험용 스트림을 열 수 없습니다.",
    action: "시험 인스턴스의 연결 상태를 확인해 주세요.",
  },
  "runtime.definition_exists": (detail) => ({
    title:
      typeof field(detail, "id") === "string"
        ? `‘${field(detail, "id")}’ 정의가 이미 있습니다.`
        : "같은 이름의 정의가 이미 있습니다.",
    action: "다른 이름을 입력하거나 목록에서 기존 정의를 수정하세요.",
  }),
  "runtime.outcome_unknown": {
    title: "실행 결과를 확인할 수 없습니다.",
    action: "이미 실행됐을 수 있습니다. 다시 시작하기 전에 실행 기록과 로그를 확인해 주세요.",
  },
  "runtime.state_changed": {
    title: "서비스가 바뀌어 중지를 되돌리지 않았습니다.",
    action: "목록에서 지금 상태와 명령을 확인한 뒤 [시작]을 눌러 주세요.",
  },
  "runtime.definition_changed": {
    title: "실행 정의가 바뀌었습니다.",
    action: "목록에서 현재 정의를 확인한 뒤 다시 시도해 주세요.",
  },
  "runtime.folder_invalid": { title: "폴더를 열 수 없습니다.", action: "WSL에 있는 폴더를 골라 주세요." },
  "runtime.folder_private": {
    title: "Devbox가 쓰는 폴더에서는 실행할 수 없습니다.",
    action: "다른 폴더를 골라 주세요.",
  },
  "runtime.folder_changed": (detail) => ({
    title: `‘${field(detail, "id")}’의 폴더가 없거나 다른 곳을 가리킵니다.`,
    action: `전에 고른 폴더는 ${path(detail)}입니다. [수정]에서 폴더를 다시 골라 주세요.`,
  }),
  "runtime.definition_limit": (detail) => ({
    title: `개인 작업은 ${field(detail, "limit")}개까지 둘 수 있습니다.`,
    action: "쓰지 않는 작업을 지운 뒤 다시 저장해 주세요.",
  }),
  "runtime.schedule_too_large": {
    title: "예약의 실행 내용을 한 번에 표시하기에는 너무 큽니다.",
    action: "선행 작업 수나 명령의 길이를 줄인 뒤 다시 확인해 주세요.",
  },
  "runtime.schedule_changed": {
    title: "예약 내용이 그사이 바뀌었습니다.",
    action: "바뀐 내용을 확인한 뒤 다시 눌러 주세요.",
  },
  "runtime.def_invalid": (detail) => {
    switch (field(detail, "reason")) {
      case "DEVBOX_RUN_FOLDER is reserved":
        return {
          title: "실행 폴더를 확인하는 데 쓰는 이름입니다.",
          action: "환경 변수나 비밀 참조에서 DEVBOX_RUN_FOLDER를 다른 이름으로 바꿔 주세요.",
        };
      case "conflicting environment sources":
        return { title: "환경 변수와 비밀 참조에 같은 이름이 있습니다.", action: "한 곳에만 남겨 주세요." };
      case "invalid Windows ports_hint":
        return {
          title: "Windows 서비스의 준비 상태를 확인할 포트 목록이 올바르지 않습니다.",
          action: "portsHint에 1부터 65535 사이의 서로 다른 포트를 최대 64개까지 지정해 주세요.",
        };
      case "config.local.toml windows.root is required":
        return {
          title: "Windows 실행 폴더가 설정되지 않았습니다.",
          action: "config.local.toml의 [windows]에 root를 지정하고 설정 → 앱 진단 → [다시 설정]을 눌러 주세요.",
        };
      default:
        return {
          title: "실행 정의가 올바르지 않습니다.",
          action: "명령과 의존 관계, 예약 시각을 확인해 주세요.",
        };
    }
  },
  "runtime.project_not_found": {
    title: "실행 정의의 프로젝트를 찾을 수 없습니다.",
    action: "프로젝트를 다시 선택해 주세요.",
  },
  "runtime.project_config_invalid": {
    title: "프로젝트 실행 설정을 읽거나 저장할 수 없습니다.",
    action: ".devbox/devbox.toml의 내용과 쓰기 권한을 확인해 주세요.",
  },
  "runtime.run_unreadable": (detail) => ({
    title:
      typeof field(detail, "id") === "string"
        ? "실행 기록 " + field(detail, "id") + "을(를) 읽지 못했습니다."
        : "서비스 실행 기록을 읽지 못했습니다.",
    action: "서비스가 중복으로 시작되지 않도록 중단했습니다. 실행 상태를 확인해 주세요.",
  }),
  "runtime.run_not_found": { title: "실행을 찾을 수 없습니다.", action: "실행 목록을 새로고침해 주세요." },
  // The detail names the service that missed its ready deadline, not one of its dependencies.
  "runtime.not_ready": (detail) => {
    const id = field(detail, "id");
    return {
      title:
        typeof id === "string" && id
          ? `서비스 ${id}이(가) 준비 시한 안에 준비되지 않았습니다.`
          : "서비스가 준비 시한 안에 준비되지 않았습니다.",
      action: "그 서비스의 ports_hint·준비 시한과 로그를 확인해 주세요.",
    };
  },
  // A run's leftover processes, build servers included, keep its Windows copy in use (I1).
  "runtime.windows_copy_busy": {
    title: "Windows 사본을 쓰는 실행이나 그 실행이 남긴 프로세스(빌드 서버 등)가 아직 끝나지 않았습니다.",
    action:
      "끝날 때까지 기다린 뒤 다시 실행하세요. 빌드 서버(dotnet build의 VBCSCompiler·MSBuild, Gradle 등)는 한동안 쓰이지 않아야 스스로 끝나므로, 바로 끝내려면 Windows 터미널에서 dotnet build-server shutdown이나 gradle --stop(Gradle Wrapper 프로젝트는 .\\gradlew --stop)을 실행하거나 작업 관리자에서 끝내세요. 모두 끝났는데도 1분 넘게 계속되면 Windows 앱 연결을 확인해 주세요.",
  },
  "windows.config_invalid": {
    title: "Windows 설정을 읽지 못해 Windows 사본으로 실행하지 않았습니다.",
    action: `config.local.toml의 [windows] 항목이나 설정 파일 형식을 고친 뒤 ${restart}`,
  },
  "windows.observer_unavailable": {
    title: "Windows 작업을 시작하지 못했습니다(명령은 실행하지 않았습니다).",
    action: "다시 실행하세요. 계속되면 설정 → 앱 진단을 확인하세요.",
  },
  "runtime.windows_copy_unavailable": {
    title: "Windows 실행 폴더를 안전하게 준비하지 못했습니다.",
    action: "Windows 앱 연결과 사본 루트 설정, 폴더 권한을 확인한 뒤 다시 시도해 주세요.",
  },
  "runtime.dependency_failed": {
    title: "선행 실행이 실패해 시작하지 않았습니다.",
    action: "실패한 실행의 로그를 확인해 주세요.",
  },
  "runtime.detect_parse": {
    title: "작업 감지 파일의 형식이 올바르지 않습니다.",
    action: "package.json의 scripts 항목과 JSON 문법을 확인해 주세요.",
  },
  "runtime.detect_io": {
    title: "작업 감지 파일을 읽을 수 없습니다.",
    action: "파일의 읽기 권한과 UTF-8 형식을 확인해 주세요.",
  },
  "runtime.detect_limit": {
    title: "작업 감지 파일이나 제안 목록이 너무 큽니다.",
    action: "파일은 1MiB, 제안 목록은 768KiB 이내로 줄여 주세요.",
  },
  "runtime.container_invalid_id": { title: "컨테이너 ID가 올바르지 않습니다.", action: "목록을 새로고침해 주세요." },
  "runtime.container_unavailable": {
    title: "Docker를 사용할 수 없습니다.",
    action: "Docker 설치와 실행 상태를 확인해 주세요.",
  },
  "runtime.container_gone": {
    title: "누른 컨테이너가 없어졌습니다.",
    action: "새로 읽은 목록에서 다시 선택해 주세요.",
  },
  "runtime.container_changed": (detail) => ({
    title: `‘${String(field(detail, "name") ?? "")}’ 컨테이너의 상태가 그사이 바뀌었습니다.`,
    action: "새로 읽은 목록에서 지금 상태를 확인하고 다시 눌러 주세요.",
  }),
  "runtime.container_failed": {
    title: "컨테이너 작업에 실패했습니다.",
    action: "Docker 상태를 확인하고 다시 시도해 주세요.",
  },
  "runtime.container_timeout": {
    title: "Docker 응답 시간이 초과되었습니다.",
    action: "목록을 새로고침하여 상태를 확인해 주세요.",
  },
  "runtime.container_output_limit": { title: "Docker 응답이 너무 큽니다.", action: "Docker 상태를 확인해 주세요." },
  "runtime.container_invalid_output": {
    title: "Docker 응답을 읽을 수 없습니다.",
    action: "Docker 상태를 확인하고 다시 시도해 주세요.",
  },
  "runtime.container_cancelled": {
    title: "컨테이너 요청이 취소되었습니다.",
    action: "목록을 새로고침하여 상태를 확인해 주세요.",
  },
  "runtime.invalid_cursor": { title: "실행 목록 위치가 올바르지 않습니다.", action: "목록을 새로고침해 주세요." },
  "runtime.owner_required": {
    title: "누구의 작업인지 정해야 합니다.",
    action: "개인이나 프로젝트를 고른 뒤 다시 시도해 주세요.",
  },
  "runtime.owner_conflict": {
    title: "요청에 적힌 프로젝트가 서로 다릅니다.",
    action: "창을 새로 고친 뒤 다시 시도해 주세요.",
  },
  "system.env_refresh_failed": {
    title: "셸 환경을 다시 읽지 못했습니다.",
    action: "로그인 셸 설정과 환경 파일 위치를 확인한 뒤 다시 시도해 주세요.",
  },
  "observe.invalid_input": { title: "관찰 요청 입력값을 확인해 주세요." },
  "observe.state_changed": { title: "프로세스가 바뀌었습니다.", action: "목록을 새로 고친 뒤 다시 확인해 주세요." },
  "observe.permission_denied": { title: "이 프로세스를 종료할 권한이 없습니다." },
  "observe.project_not_found": { title: "관찰할 프로젝트를 찾을 수 없습니다." },
  "observe.source_without_project": {
    title: "이 컨테이너가 어느 프로젝트의 것인지 알 수 없습니다.",
    action: "파일 위치는 등록된 프로젝트의 컨테이너 로그에서만 열 수 있습니다.",
  },
  "observe.invalid_regex": { title: "로그 검색 정규식이 올바르지 않습니다." },
  "observe.file_outside_roots": { title: "등록한 프로젝트·노트 폴더·/var/log 안의 파일만 읽을 수 있습니다." },
  "observe.source_unavailable": {
    title: "관찰 정보를 읽을 수 없습니다.",
    action: "프로세스·파일 경로와 컨테이너 상태를 확인해 주세요.",
  },
  "observe.run_not_found": { title: "실행 기록을 찾을 수 없습니다." },
  "observe.invalid_cursor": { title: "로그 파일이 바뀌었습니다.", action: "처음부터 다시 검색해 주세요." },
  "observe.limit_exceeded": {
    title: "조회가 허용 크기를 넘었습니다.",
    action: "조회 범위를 줄인 뒤 다시 시도해 주세요.",
  },
  "observe.stream_unsupported": { title: "이 연결에서는 실시간 로그를 볼 수 없습니다." },
  "activity.invalid_rules": {
    title: "개인정보 규칙에 고칠 항목이 있습니다.",
    action: "표시된 규칙을 고친 뒤 다시 저장해 주세요.",
  },
  "activity.invalid_range": {
    title: "활동 기록 기간이 올바르지 않습니다.",
    action: "시작일과 종료일을 확인해 주세요.",
  },
  "activity.invalid_input": { title: "활동 기록 요청 입력값을 확인해 주세요." },
  "activity.config_unavailable": {
    title: "설정 파일에 규칙을 저장하지 못했습니다.",
    action: "config.toml이 일반 파일인지, TOML 형식이 맞는지 확인해 주세요.",
  },
  // Saving would replace what the user wrote in that file's [activity].
  "activity.config_invalid": (d) => ({
    title: `${configFile(d)}의 [activity]를 읽지 못해 규칙을 저장하지 않았습니다.`,
    action: `그 파일의 [activity]를 직접 고친 뒤 ${restart}`,
  }),
  "system.unavailable": { title: "데몬 정보를 읽지 못했습니다." },
};

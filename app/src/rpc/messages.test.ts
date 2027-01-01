import { type DefinitionProblem, RPC_ERROR_CODES } from "./gen/rpc";
import { localizedError, messageFor, messageText } from "./messages";

test("all generated codes have Korean messages and uncertain results stay explicit", () => {
  for (const code of RPC_ERROR_CODES) expect(messageFor(code).title).toMatch(/[가-힣]/);
  expect(messageFor("connection_lost").title).toContain("결과");
  expect(messageFor("result_unknown").title).toContain("결과");
  expect(messageFor("result_unknown").action).toContain("확인");
  expect(messageFor("request_capacity").title).toContain("실행하지 않았습니다");
  expect(messageFor("projects.path_invalid", { path: "/hello" }).title).toContain("/hello");
  expect(messageFor("cancelled").title).not.toContain("되돌");
});

test("workflow and workspace errors have their own guidance instead of a generic diagnostic", () => {
  for (const code of RPC_ERROR_CODES) {
    if (code.startsWith("workflows.") || code.startsWith("workspaces.")) {
      expect(messageFor(code).title, code).not.toBe(messageFor("internal").title);
    }
  }
  expect(messageText("workflows.cycle")).toContain("앞 단계 조건을 바꾸세요");
  expect(messageText("workflows.sensitive", { input: "private-text" })).not.toContain("private-text");
  expect(messageText("workspaces.unsafe_member")).toContain("소유 프로젝트와 작업 폴더");
  expect(messageFor("workspaces.not_found").action).toContain("목록을 다시 확인");
});

test("an unconfirmed workflow calls for checking the execution record before any further request", () => {
  const message = messageFor("workflows.unconfirmed");
  expect(message.title).toContain("처리 여부를 확인하지 못했습니다");
  expect(message.action).toContain("자동으로 다시 보내지 않습니다");
  expect(message.action).toContain("다시 요청하기 전에 실행 기록을 확인하세요");
});

test("agent errors use actual generated file details and terminal codes", () => {
  expect(messageFor("agents.base_dirty", { files: ["src/main.rs"] }).action).toContain("src/main.rs");
  expect(messageFor("agents.conflict", { files: ["app.tsx"] }).action).toContain("app.tsx");
  expect(messageFor("agents.conflict", { files: [1, null] }).action).not.toContain("null");
  expect(messageFor("terminal.cwd_invalid").action).toContain("WSL");
  expect(messageFor("terminal.title_too_long", { limit: 256 }).action).toContain("256");
  // A send that came before the agent reads its input says when to send it again.
  expect(messageFor("agents.tool_starting")).toEqual({
    title: "에이전트가 시작하는 중입니다.",
    action: "터미널에 에이전트 화면이 나타나면 다시 보내세요.",
  });
  // A send with a control character, which the agent's terminal would take as a key, says what
  // to remove. MCP joins the same two sentences.
  expect(messageFor("agents.control_characters")).toEqual({
    title: "보낼 글에 제어 문자가 있어 보내지 않았습니다.",
    action:
      "제어 문자는 터미널에서 키 입력으로 처리됩니다. 탭·줄바꿈 말고 다른 제어 문자(터미널 출력의 색 코드 등)를 지운 뒤 다시 보내세요.",
  });
  for (const code of ["agents.tool_missing", "projects.launch_tool_missing"] as const) {
    expect(messageFor(code, { command: "pi" })).toEqual({
      title: "pi 명령을 찾을 수 없습니다.",
      action: "설정 → 앱 진단 → 환경 점검에서 설치 방법을 확인하세요.",
    });
  }
});

test("a conversation that is not imported names the folder's settings when they are why", () => {
  expect(messageFor("agents.import_refused", { reason: "folderSettings" }).action).toContain("폴더 설정을 확인");
  expect(messageFor("agents.import_refused", { reason: "notFound" }).action).toBe(
    "대화와 폴더를 확인하고 다시 가져오세요.",
  );
});

test("a delegated task says what keeps it from running again", () => {
  expect(messageFor("agents.children_changed").title).toBe("함께 멈출 맡긴 작업이 바뀌었습니다");
  expect(messageFor("agents.seats_full").title).toBe("함께 실행할 수 있는 맡긴 작업이 모두 실행 중입니다");
  expect(messageFor("agents.folder_shared", { task: { title: "검토" } }).title).toBe(
    "검토 작업이 같은 폴더에서 실행 중입니다",
  );
});

test("a folder is told of settings files only where there are any", () => {
  expect(messageFor("agents.folder_trust", { files: [".codex/config.toml"] }).title).toBe(
    "이 폴더에 도구 설정 파일이 있습니다",
  );
  expect(messageFor("agents.folder_trust", { files: [] })).toEqual({
    title: "이 폴더에서 이 도구를 쓸지 확인하지 않았습니다",
    action: "이 폴더에서 쓸지 고른 뒤 다시 시작하세요.",
  });
});

test("a first instruction the tool would run as a command says why it is not sent and what to do", () => {
  expect(messageFor("agents.first_instruction_command", { tool: "Antigravity" })).toEqual({
    title:
      "`!`나 `/`로 시작하는 줄은 Antigravity가 셸 명령이나 도구 명령으로 실행할 수 있어 첫 지시로 보내지 않습니다.",
    action: "해당 줄 앞에 설명을 붙이거나, 작업을 만든 뒤 터미널에서 직접 입력하세요.",
  });
  expect(messageFor("agents.first_instruction_command").title).toContain("이 도구가 셸 명령이나");
});

test("a prompt a tool could read as an option says why it is not passed and which forms take it", () => {
  expect(messageFor("agents.prompt_option", { tool: "Mine" })).toEqual({
    title: "`-`로 시작하는 지시는 Mine가 옵션으로 읽을 수 있어 인자로 넘기지 않습니다.",
    action:
      '앞에 다른 말을 붙여 다시 시작하세요. 도구가 받는다면 도구 프로필의 promptArg를 "--prompt="처럼 =로 끝나게 적거나 "--"로 바꿔도 됩니다.',
  });
  expect(messageFor("agents.prompt_option").title).toContain("이 도구가 옵션으로");
});

test("a refused image says what is wrong with it", () => {
  for (const [reason, title, action] of [
    ["type", "PNG, JPEG, GIF, WebP 그림만 보낼 수 있습니다", "다른 형식으로 바꿔 다시 넣으세요."],
    ["size", "그림은 모두 합쳐 10 MiB까지 보낼 수 있습니다", "크기를 줄이거나 몇 개를 빼세요."],
    ["count", "한 지시에 그림을 8개까지 넣을 수 있습니다", "몇 개를 빼세요."],
    ["hash", "올리는 동안 그림이 바뀌었습니다", "다시 넣으세요."],
  ]) {
    expect(messageFor("agents.image_refused", { reason })).toEqual({ title, action });
  }
});

test("a leftover hooks folder beside the work folder is named, with what to do about it", () => {
  const path = "/home/u/projects/web-agents/fix.agy-hooks";
  expect(messageFor("agents.hooks_folder_exists", { path })).toEqual({
    title: `작업 폴더 옆에 이 작업의 것이 아닌 폴더가 이미 있어 시작하지 못했습니다: ${path}`,
    action: "그 폴더를 지우거나 이름을 바꾼 뒤 다시 시도하세요.",
  });
});

test("a failed teardown identifies the command to fix and how to get the folder listed again", () => {
  // The index is 1-based, as the daemon sends it. The command's text is not in the error.
  expect(messageFor("agents.teardown_failed", { index: 2, exit_code: 3 })).toEqual({
    title: "정리 명령이 실패했습니다(종료 코드 3).",
    action:
      "필요한 변경을 작업 폴더 밖에 보관하세요. 프로젝트 설정 파일 .devbox/devbox.toml의 [agent] teardown 2번째 명령을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 설정 → 에이전트 → 정리 후보에 다시 표시됩니다.",
  });
  // No exit code: devbox stopped it at its 60-second limit, or it was killed.
  expect(messageFor("agents.teardown_failed", { index: 1, exit_code: null })).toEqual({
    title: "정리 명령이 60초 제한 시간을 넘겨 중단됐거나 강제로 종료됐습니다.",
    action:
      "필요한 변경을 작업 폴더 밖에 보관하세요. 프로젝트 설정 파일 .devbox/devbox.toml의 [agent] teardown 1번째 명령을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 설정 → 에이전트 → 정리 후보에 다시 표시됩니다.",
  });
  // Without a usable detail the sentences say neither the number nor how it ended.
  expect(messageFor("agents.teardown_failed")).toEqual({
    title: "정리 명령이 실패했습니다.",
    action:
      "필요한 변경을 작업 폴더 밖에 보관하세요. 프로젝트 설정 파일 .devbox/devbox.toml의 [agent] teardown 명령을 고치세요. 폴더를 작업 종료 시점의 상태로 맞춰야 설정 → 에이전트 → 정리 후보에 다시 표시됩니다.",
  });
});

test("a work folder with submodules says devbox keeps it and gives the command that removes it, the folder quoted", () => {
  expect(messageFor("agents.worktree_has_submodules", { path: "/home/me/app/.devbox/worktrees/fix" })).toEqual({
    title: "하위 모듈이 있는 작업 폴더는 devbox가 지우지 않습니다.",
    action:
      "작업 폴더를 지우면 Git이 무시하는 파일도 함께 삭제됩니다. 필요한 파일은 미리 작업 폴더 밖에 보관하세요. 하위 모듈의 변경은 커밋하고 커밋은 push한 뒤 프로젝트 폴더의 터미널에서 git worktree remove --force '/home/me/app/.devbox/worktrees/fix'로 직접 지우세요.",
  });
  // A space or a quote in the path stays inside the one word the shell reads.
  const quoted = messageFor("agents.worktree_has_submodules", { path: "/home/me/my app/it's" }).action;
  expect(quoted).toContain(String.raw`git worktree remove --force '/home/me/my app/it'\''s'로`);
  // Deleting the folder by hand would leave it registered, and its branch never listed again.
  expect(quoted).not.toMatch(/rm -rf/);
});

test("discard_snapshot_unavailable distinguishes confirmed submodules, failed submodule checks, and generic failures", () => {
  expect(messageFor("agents.discard_snapshot_unavailable", { reason: "submodule_safety" }).title).toContain(
    "하위 모듈의 저장소를 보호하기 위해",
  );
  expect(messageFor("agents.discard_snapshot_unavailable", { reason: "submodule_check_failed" }).title).toContain(
    "하위 모듈 여부를 확인하지 못해",
  );
  expect(messageFor("agents.discard_snapshot_unavailable", { reason: "listing_bytes" }).title).toContain(
    "삭제할 파일의 상태를 확인하지 못했습니다",
  );
});

test("actionable agent errors for copy failure, pane capture failure, and opencode exit words", () => {
  expect(messageFor("agents.copy_failed", { path: ".env.local", reason: "exists" }).title).toContain(".env.local");
  expect(messageFor("agents.copy_failed", { path: null, reason: "unsafe_path" }).title).toContain("심볼릭 링크");
  expect(messageFor("agents.pane_capture_unavailable").title).toContain("터미널 상태를 확인하지 못해");
  expect(messageFor("agents.exit_command_blocked", { command: "exit" }).title).toContain("`exit`");
});

test("an unready Windows job holder says to run again and where to look", () => {
  // The bootstrap refuses before it writes its assignment receipt, which comes before any
  // command, so "run again" is safe and the copy says the command did not run.
  expect(messageFor("windows.observer_unavailable")).toEqual({
    title: "Windows 작업을 시작하지 못했습니다(명령은 실행하지 않았습니다).",
    action: "다시 실행하세요. 계속되면 설정 → 앱 진단을 확인하세요.",
  });
});

test("a busy Windows copy names a live run and leftover build servers, and how to end them", () => {
  const busy = messageFor("runtime.windows_copy_busy");
  // A toast headline shows the title alone, so the title names both causes by itself.
  expect(busy).toEqual({
    title: "Windows 사본을 쓰는 실행이나 그 실행이 남긴 프로세스(빌드 서버 등)가 아직 끝나지 않았습니다.",
    action:
      "끝날 때까지 기다린 뒤 다시 실행하세요. 빌드 서버(dotnet build의 VBCSCompiler·MSBuild, Gradle 등)는 한동안 쓰이지 않아야 스스로 끝나므로, 바로 끝내려면 Windows 터미널에서 dotnet build-server shutdown이나 gradle --stop(Gradle Wrapper 프로젝트는 .\\gradlew --stop)을 실행하거나 작업 관리자에서 끝내세요. 모두 끝났는데도 1분 넘게 계속되면 Windows 앱 연결을 확인해 주세요.",
  });
  // PowerShell, Windows Terminal's default shell, runs a script of the current folder only with a
  // path: `.\gradlew`, which cmd also takes. The backslash must reach the screen (a literal "\g"
  // in a TS string would not).
  expect(busy.action).toContain(String.raw`.\gradlew --stop`);
  // From WSL these commands reach only the Linux servers. A release that needs a probe can take
  // about a minute, so the connection hint waits that long.
  // "Gradle daemon" stays a build server: 데몬 is the devbox daemon on diagnostics screens only.
  expect(`${busy.title} ${busy.action}`).not.toMatch(/데몬|영수증|receipt/);
});

test("a plain error line gives what happened, then what to do when the table says", () => {
  expect(messageText("notes.disabled")).toBe(
    `${messageFor("notes.disabled").title} ${messageFor("notes.disabled").action}`,
  );
  expect(messageText("notes.disabled")).toContain("설정 → 앱 진단 → [다시 설정]");
  // A code without a next action is its title alone, with no trailing space or "undefined".
  expect(messageFor("cancelled").action).toBeUndefined();
  expect(messageText("cancelled")).toBe(messageFor("cancelled").title);
  expect(messageText("agents.base_dirty", { files: ["a.rs"] })).toContain("a.rs");
});

test("a plain error line ends with the error's diagnostic ID when it has one", () => {
  expect(messageText("internal", undefined, "diag-1")).toBe(
    "예상하지 못한 문제가 생겼습니다. 진단 ID를 복사해 두면 원인을 찾을 수 있습니다. · 진단 diag-1",
  );
  expect(messageText("cancelled", undefined, "diag-2")).toBe("요청이 취소되었습니다. · 진단 diag-2");
  expect(messageText("internal")).not.toContain("· 진단");
});

test("a taken branch name names the branch and says a work folder can be the cause too", () => {
  expect(messageFor("agents.branch_exists", { branch: "agent/fix-login" })).toEqual({
    title: "같은 이름의 브랜치나 작업 폴더가 이미 있습니다: agent/fix-login",
    action: "브랜치 이름을 바꿔 다시 시작해 주세요.",
  });
  // Without a usable branch in the detail, the sentence stands without the name.
  for (const detail of [undefined, {}, { branch: "" }, { branch: 7 }])
    expect(messageFor("agents.branch_exists", detail).title).toBe("같은 이름의 브랜치나 작업 폴더가 이미 있습니다.");
  expect(messageFor("agents.slug_exhausted")).toEqual({
    title: "같은 이름의 에이전트 작업이 너무 많습니다.",
    action: "다른 제목을 입력하거나 브랜치 이름을 직접 입력해 주세요.",
  });
});

test("redaction failure actions distinguish capacity and rejected server input", () => {
  expect(messageFor("api.redaction_failed", { reason: "capacity" }).action).toContain("크기");
  expect(messageFor("api.redaction_failed", { reason: "input" }).action).toContain("서버 응답");
  const matcher = messageFor("api.redaction_failed", { reason: "matcher" }).action;
  expect(matcher).toContain("다시 시도");
  expect(matcher).toContain("쿠키");
  expect(matcher).toContain("크기");
  expect(messageFor("api.redaction_failed", { reason: "fixture-sensitive-detail" }).action).not.toContain(
    "fixture-sensitive-detail",
  );
});

test("response export distinguishes pending history from unavailable provenance without echoing details", () => {
  expect(messageFor("notes.response_unavailable", { reason: "pending" }).title).toContain("저장");
  expect(messageFor("notes.response_unavailable", { reason: "provenance" }).action).toContain("이전 세션");
  expect(messageFor("notes.append_uncertain").action).toContain("같은 작업");
  const reasons = ["pending", "origin", "provenance", "history", "incomplete", "redaction", "size", "encoding"];
  for (const code of ["notes.response_unavailable", "api.response_export_failed"] as const) {
    const messages = reasons.map((reason) => messageFor(code, { reason }));
    expect(new Set(messages.map((m) => m.title)).size).toBe(reasons.length);
    expect(messages.every((m) => m.action)).toBe(true);
    expect(messageFor(code, { reason: "encoding" }).action).toContain("UTF-8");
    expect(messageFor(code, { reason: "redaction" }).title).toContain("비밀");
    for (const reason of ["constructor", "__proto__", "toString", ["pending"]]) {
      expect(messageFor(code, { reason })).toEqual(messageFor(code));
    }
    expect(JSON.stringify(messageFor(code, { reason: "fixture-sensitive-detail" }))).not.toContain("fixture-sensitive");
  }
});

test("a row that is not changed says why, in the note's own lines", () => {
  const title = (code: "notes.front_problem" | "notes.row_problem" | "notes.invalid_value", problem: unknown) =>
    messageFor(code, { problem }).title;
  expect(messageFor("notes.state_changed", { what: "value", current: "done" })).toEqual({
    title: "다른 곳에서 이 값을 먼저 바꿨습니다.",
    action: "지금 값을 확인한 뒤 다시 시도해 주세요.",
  });
  expect(messageFor("notes.state_changed", { what: "row", current: null }).title).toContain(
    "내용이 바뀌어 같은 행인지 확인하지 못했습니다",
  );
  expect(messageFor("notes.state_changed", { what: "definition", current: null }).title).toContain("속성이나 선택지가");
  expect(title("notes.front_problem", { kind: "open" })).toBe("맨 앞의 `---`가 닫히지 않아 속성을 고칠 수 없습니다.");
  expect(title("notes.front_problem", { kind: "too_large" })).toBe("속성이 64 KiB를 넘어 고칠 수 없습니다.");
  expect(title("notes.front_problem", { kind: "twice", key: "기한", first: 2, second: 4 })).toBe(
    "`기한` 속성이 두 번 있습니다(2번째 줄, 4번째 줄).",
  );
  expect(title("notes.front_problem", { kind: "unread", line: 7 })).toBe(
    "이 값은 여기서 고칠 수 없는 모양입니다(7번째 줄).",
  );
  // Also for nested and unclosed values.
  expect(title("notes.front_problem", { kind: "not_properties", line: 3 })).toBe(
    "맨 앞 `---` 사이에서 속성 이름이나 값의 범위를 확인할 수 없어 고치지 않았습니다(3번째 줄).",
  );
  expect(messageFor("notes.front_problem", { problem: { kind: "open" } }).action).toBe("원문에서 고쳐 주세요.");
  expect(messageFor("notes.row_problem", { problem: { kind: "same_id", paths: ["a.md", "b.md"] } })).toEqual({
    title: "같은 행 ID를 쓰는 노트가 또 있습니다.",
    action: "[새 행으로 만들기]로 하나에 새 ID를 붙여 주세요.",
  });
  expect(title("notes.row_problem", { kind: "uncertain", line: 4 })).toBe("속성 이름을 확인할 수 없습니다(4번째 줄).");
  expect(title("notes.row_problem", { kind: "bad_row_id" })).toBe("행 ID에 쓸 수 없는 글자가 있습니다.");
  const values = [
    [{ kind: "number" }, "숫자만 적을 수 있습니다. 예: 12, -3.5"],
    [{ kind: "date" }, "있는 날짜를 YYYY-MM-DD로 적어 주세요."],
    [{ kind: "option", value: "x" }, "없는 선택지입니다."],
    [{ kind: "long" }, "1,000자까지 적을 수 있습니다."],
    [{ kind: "checkbox" }, "이 속성에 쓸 수 없는 값입니다."],
    [{ kind: "shape" }, "이 속성에 쓸 수 없는 값입니다."],
  ] as const;
  for (const [problem, text] of values) expect(title("notes.invalid_value", problem)).toBe(text);
});

test("a definition that is not changed says what is wrong and in which line", () => {
  const texts: [Partial<DefinitionProblem>, string][] = [
    [{ kind: "open_fence", line: 3 }, "`devbox-db` 블록이 닫히지 않았습니다. (3번째 줄)"],
    [
      { kind: "two_blocks", line: 9, found: "3" },
      "이 페이지에 데이터베이스 블록이 둘 이상 있습니다. 하나만 남겨 주세요. (9번째 줄)",
    ],
    [{ kind: "bad_json", line: 6 }, "JSON으로 읽을 수 없습니다. (6번째 줄)"],
    [
      { kind: "repeated", at: "fields[3].key", found: "status" },
      '같은 이름이나 ID가 두 번 있습니다: `fields[3].key` "status"',
    ],
    [
      { kind: "unknown_version", at: "version", line: 5, found: "2" },
      "이 앱이 모르는 판입니다: 2. 앱을 업데이트해 주세요. (5번째 줄)",
    ],
    [
      { kind: "unknown_type", at: "fields[2].type", found: "relation" },
      '모르는 종류입니다: `fields[2].type` "relation"',
    ],
    [{ kind: "wrong_shape", at: "views[1].groupBy" }, "값의 모양이 맞지 않습니다: `views[1].groupBy`"],
    [{ kind: "wrong_shape", line: 4 }, "값의 모양이 맞지 않습니다. (4번째 줄)"],
    [{ kind: "bad_name", at: "fields[0].key", found: "yes" }, '쓸 수 없는 이름입니다: `fields[0].key` "yes"'],
    [
      { kind: "unknown_name", at: "views[0].columns[2]", found: "담당" },
      '없는 속성이나 선택지를 가리킵니다: `views[0].columns[2]` "담당"',
    ],
    [
      { kind: "limit", at: "devbox-db", found: "768 KiB" },
      "데이터베이스 정의가 한 페이지에 들어가지 않습니다(768 KiB). 속성이나 선택지를 줄여 주세요.",
    ],
    [{ kind: "limit", at: "fields", found: "65개(64개까지)" }, "한도를 넘었습니다: `fields` 65개(64개까지)"],
    [{ kind: "limit", line: 4, found: "33겹(32겹까지)" }, "한도를 넘었습니다: 33겹(32겹까지) (4번째 줄)"],
    [{ kind: "same_id", paths: ["a.md", "b.md"] }, "같은 ID의 데이터베이스가 또 있습니다."],
  ];
  // Without a line it is the change that cannot be, and the page is right.
  for (const [problem, text] of texts)
    expect(messageFor("notes.definition_problem", { problem: { paths: [], ...problem } })).toEqual(
      problem.line
        ? { title: `정의에 문제가 있어 바꾸지 않았습니다. ${text}`, action: "원문에서 고쳐 주세요." }
        : { title: "이렇게 바꿀 수 없습니다.", action: text },
    );
  expect(messageFor("notes.definition_problem").title).toBe("정의에 문제가 있어 바꾸지 않았습니다.");
  expect(messageFor("notes.field_in_use", { views: ["상태별"] })).toEqual({
    title: "이 속성으로 묶은 보드가 있어 지우지 않았습니다: 상태별.",
    action: "보드의 묶음을 바꾸거나 보드를 지운 뒤 다시 시도해 주세요.",
  });
  expect(messageFor("notes.field_in_use", { views: ["상태별", "단계"] }).title).toContain(": 상태별, 단계.");
  expect(messageFor("notes.field_in_use").title).toBe("이 속성으로 묶은 보드가 있어 지우지 않았습니다.");
});

test("a database or a row that is not made says what is there already", () => {
  expect(messageFor("notes.id_taken", { path: "운영/점검.md", free: "ops-2" })).toEqual({
    title: "이미 쓰는 ID입니다(운영/점검.md).",
    action: "다른 ID를 적어 주세요.",
  });
  expect(messageFor("notes.id_taken", { path: "운영/점검 2.md", free: "ops-2-10" }).title).toBe(
    "이미 쓰는 ID입니다(운영/점검 2.md).",
  );
  const free = "가".repeat(62) + "-2";
  expect(messageFor("notes.id_taken", { path: "점검.md", free }).title).toBe("이미 쓰는 ID입니다(점검.md).");
  expect(messageFor("notes.id_taken").title).toBe("이미 쓰는 ID입니다.");
  expect(messageFor("notes.already_row", { database: "자산" })).toEqual({
    title: "이미 다른 데이터베이스의 행입니다: 자산.",
    action: "그 노트의 devbox-row를 지운 뒤 다시 추가해 주세요.",
  });
  // An empty `devbox-row` names none.
  for (const detail of [undefined, { database: "" }])
    expect(messageFor("notes.already_row", detail).title).toBe("이미 다른 데이터베이스의 행입니다.");
  const values = [{ key: "status", value: "todo", raw: "todo" }];
  for (const detail of [undefined, { values }])
    expect(messageFor("notes.row_has_values", detail)).toEqual({
      title: "이 노트에 이미 값이 있어 아직 추가하지 않았습니다.",
      action: "값을 확인한 뒤 [그대로 추가]를 눌러 주세요.",
    });
});

test("no message attaches the wrong particle to 파일", () => {
  const detail = { file: "/f/config.toml", path: "/p", files: ["a.rs"], names: ["N"], message: "m", index: 0 };
  for (const code of [...RPC_ERROR_CODES, "connection_lost"] as const)
    for (const message of [messageFor(code), messageFor(code, detail)])
      expect(`${code}: ${message.title} ${message.action ?? ""}`).not.toMatch(/파일를|파일가/);
});

test("settings-file errors name the file and where to recover", () => {
  expect(messageFor("secrets.config_invalid", { file: "/home/me/.config/devbox/config.toml" }).action).toContain(
    "/home/me/.config/devbox/config.toml",
  );
  for (const code of [
    "notes.disabled",
    "search.disabled",
    "search.notes_disabled",
    "windows.config_invalid",
  ] as const) {
    expect(messageFor(code).action).toContain("설정 파일 형식");
    expect(messageFor(code).action).toContain("설정 → 앱 진단 → [다시 설정]");
  }
});

test("mcp_http_unauthorized_reports_auth_or_permission", () => {
  const action = "인증 설정(토큰·헤더)이나 OAuth 승인을 확인해 주세요.";
  const titles = {
    401: "서버가 인증을 받지 않았습니다(HTTP 401).",
    403: "서버가 이 요청을 허락하지 않았습니다(HTTP 403).",
  } as const;
  for (const status of [401, 403] as const) {
    const message = messageFor("api.stream_rejected", { reason: "unauthorized", status });
    expect(message).toEqual({ title: titles[status], action });
    expect(message.title).not.toContain("하위 프로토콜");
  }
});

test("not_ready identifies the requested service without implying dependencies", () => {
  const message = messageFor("runtime.not_ready", { id: "api" });
  expect(message.title).toContain("api");
  expect(message.action).toBe("그 서비스의 ports_hint·준비 시한과 로그를 확인해 주세요.");
  expect(JSON.stringify(message)).not.toContain("선행");
  for (const detail of [undefined, {}, { id: "" }, { id: 3 }]) {
    const fallback = messageFor("runtime.not_ready", detail);
    expect(fallback.title).toBe("서비스가 준비 시한 안에 준비되지 않았습니다.");
    expect(fallback.action).toBe(message.action);
  }
});

test("resume_metadata_failure_explains_record_recovery", () => {
  const { title, action } = messageFor("agents.session_metadata", { diagnostic: {} });
  expect(title).toBe("에이전트의 대화 기록을 확인하지 못했습니다.");
  expect(action).not.toContain("잠시 뒤");
  expect(action).toContain("[같은 지시로 새 작업]");
  expect(action).toContain("Codex 대화 기록을 찾지 못해 이 작업은 재개할 수 없습니다.");
});

test("a transient Codex record read error asks to retry the resume", () => {
  const { title, action } = messageFor("agents.session_metadata", { diagnostic: "unavailable" });
  expect(title).toBe("에이전트의 대화 기록을 읽지 못했습니다.");
  expect(action).toBe(
    "잠시 뒤 [재개]를 다시 눌러 주세요. 계속 실패하면 작업 폴더와 파일은 그대로 있으니 [같은 지시로 새 작업]으로 다시 시작하세요.",
  );
  for (const detail of [{ diagnostic: "missing" }, { diagnostic: "bogus" }, {}, undefined]) {
    const old = messageFor("agents.session_metadata", detail);
    expect(old.title).toBe("에이전트의 대화 기록을 확인하지 못했습니다.");
    expect(old.action).toContain("Codex 대화 기록을 찾지 못해 이 작업은 재개할 수 없습니다.");
  }
});

test("terminal link refusals say what happened and how to unlink a project's shells", () => {
  expect(messageFor("terminal.launch_owned").title).toBe("시작 구성이 연 터미널은 프로젝트 연결을 바꿀 수 없습니다.");
  expect(messageFor("terminal.origin_unconfirmed")).toEqual({
    title: "연 방법을 알 수 없는 터미널입니다.",
    action: "터미널과 바꿀 프로젝트를 확인한 뒤 다시 시도해 주세요.",
  });
  expect(messageFor("terminal.state_changed")).toEqual({
    title: "그사이 터미널의 프로젝트 연결이 바뀌었습니다.",
    action: "지금 연결을 확인하고 다시 골라 주세요.",
  });
  expect(messageFor("projects.in_use").action).toBe(
    "열린 에이전트 작업과 터미널을 끝내세요. 직접 연 터미널은 [프로젝트 연결 바꾸기…]로 연결만 풀어도 됩니다. 남은 작업 폴더, 브랜치와 이 PC 실행 정의도 정리한 뒤 다시 시도하세요.",
  );
});

test("stream_rejected without status omits HTTP undefined, unknown codes fall back safely, and projects.in_use names agent tasks", () => {
  expect(messageFor("api.stream_rejected", { reason: "status" }).title).not.toContain("undefined");
  expect(messageFor("api.stream_rejected", { reason: "status", status: Number.NaN }).title).not.toContain("NaN");
  expect(messageFor("api.stream_rejected", { reason: "status", status: 502 }).title).toContain("(HTTP 502)");
  expect(messageFor("unknown.future_code" as never).title).toBe("예상하지 못한 문제가 생겼습니다.");
  expect(messageFor("toString" as never).title).toBe("예상하지 못한 문제가 생겼습니다.");
  expect(messageText("unknown.future_code" as never, undefined, "diag-1")).toContain("진단 diag-1");
  expect(messageFor("projects.in_use").action).toContain("열린 에이전트 작업과 터미널을");
  expect(localizedError(new Error("프로젝트 밖의 파일입니다."), "기본")).toBe("프로젝트 밖의 파일입니다.");
  expect(localizedError(new SyntaxError('Unexpected token "한"'), "기본")).toBe("기본");
  expect(localizedError(new Error("ENOENT: no such file or directory, open 'C:\\Users\\지훈\\a'"), "기본")).toBe(
    "기본",
  );
});

const USERS = [
  { kind: "agent", id: "a1", name: "로그인 고치기" },
  { kind: "terminal", id: "t1", name: "zsh" },
  { kind: "run", id: "r1", name: "web" },
  { kind: "terminal", id: "t2", name: "fish" },
];

test("a used work folder names three of its users and counts the rest", () => {
  expect(messageFor("agents.folder_in_use", { users: USERS, total: 25 })).toEqual({
    title: "다른 곳에서 쓰고 있어 작업 폴더를 지우지 않았습니다.",
    action: '작업 "로그인 고치기", 터미널 "zsh", 실행 "web" 외 22개를 끝내거나 다른 폴더로 옮긴 뒤 다시 시도하세요.',
  });
  expect(messageFor("agents.folder_in_use", { users: USERS.slice(0, 2), total: 2 }).action).toBe(
    '작업 "로그인 고치기", 터미널 "zsh"을(를) 끝내거나 다른 폴더로 옮긴 뒤 다시 시도하세요.',
  );
  expect(messageFor("agents.folder_use_unknown")).toEqual({
    title: "작업 폴더를 쓰는 곳이 있는지 확인하지 못해 지우지 않았습니다.",
    action: "잠시 뒤 다시 시도하세요.",
  });
});

test("a refused conversation points to the terminal available in its folder", () => {
  const { action } = messageFor("agents.chat_unsupported", { tool: "Claude Code" });
  expect(action).toContain("설치한 도구의 실행 파일을 직접 지정");
  expect(action).toContain("[여기서 터미널 열기]");
});

test("uncertain tool lookup and damaged service records say what could not be checked", () => {
  expect(messageFor("agents.tool_unavailable").title).toContain("확인하지 못했습니다");
  expect(messageFor("runtime.run_unreadable", { id: "damaged" }).title).toContain("damaged");
  expect(messageFor("runtime.run_unreadable").title).not.toContain("undefined");
});

test("a changed profile names both tools and how to continue", () => {
  const { title } = messageFor("agents.chat_tool_changed", { original: "Antigravity", current: "OpenCode" });
  expect(title).toMatch(/Antigravity.*OpenCode.*프로필을 되돌리거나 새 작업/);
});

// The daemon refuses a note for its size, its depth and its time with one code.
test("a refused note is not told that it is over a size alone", () => {
  const { title, action } = messageFor("notes.too_large", { limit: 12582912 });
  expect(title).toContain("복잡");
  expect(title).not.toContain("허용 크기");
  expect(action).toContain("나눈 뒤");
});

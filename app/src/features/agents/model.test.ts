import {
  type AgentFilter,
  attentionCount,
  attentionNote,
  branchNameProblem,
  DEFAULT_AGENT_FILTER,
  failureLabel,
  fillTemplate,
  filterTasks,
  groupByUrgency,
  hookMissing,
  isAgentFilterActive,
  nextWaiting,
  previewBranch,
  repeatKind,
  titleSlug,
} from "./model";
import { chatTask, profiles, task } from "./test-fixtures";

test("urgency keeps requests separate from idle tasks, others newest and excludes closed after 24 hours", () => {
  const now = 100 * 3600_000;
  const groups = groupByUrgency(
    [
      task("r", "running", 5),
      task("w", "waiting", 9),
      task("i", "idle", 3),
      task("f", "failed", 4),
      task("c", "closed", now - 1000),
      task("old", "closed", now - 24 * 3600_000),
      task("p", "preparing", 1),
      task("v", "review", 2),
      task("r2", "running", 6),
    ],
    now,
  );
  expect(groups.map((g) => [g.key, g.items.map((t) => t.id)])).toEqual([
    ["attention", ["w"]],
    ["failed", ["f"]],
    ["review", ["v"]],
    ["running", ["r2", "r"]],
    ["preparing", ["p"]],
    ["idle", ["i"]],
    ["closed", ["c"]],
  ]);
  expect(nextWaiting(groups)).toBe("w");
  expect(nextWaiting(groups, "w")).toBe("w");
  expect(nextWaiting(groups, "i")).toBe("w");
  expect(nextWaiting(groupByUrgency([task("r", "running", 1)], now))).toBeUndefined();
});

test("urgency reads each row's sort keys once even on timestamp ties and keeps the original tasks", () => {
  let timeReads = 0;
  let idReads = 0;
  const row = (id: string, at: number) =>
    Object.freeze({
      ...task(id, "running"),
      get updatedMs() {
        timeReads += 1;
        return at;
      },
      get id() {
        idReads += 1;
        return id;
      },
    });
  const items = [row("d", 3), row("c", 2), row("b", 3), row("a", 3), row("e", 1)];
  const original = items.slice();
  Object.freeze(items);
  const [group] = groupByUrgency(items, 10);
  expect(timeReads).toBe(items.length);
  expect(idReads).toBeLessThanOrEqual(items.length);
  expect(group!.items.map((item) => original.indexOf(item))).toEqual([3, 2, 0, 1, 4]);
});

test("filterTasks filters by project, profile, and state buckets", () => {
  const items = [
    { ...task("a1", "waiting"), projectId: "a", profile: "claude" },
    { ...task("a2", "idle"), projectId: "a", profile: "codex" },
    { ...task("b1", "preparing"), projectId: "b", profile: "claude" },
    { ...task("b2", "review"), projectId: "b", profile: "codex" },
    { ...task("b3", "failed"), projectId: "b", profile: "claude" },
    { ...task("b4", "closed"), projectId: "b", profile: "claude" },
  ];
  const all = { kind: "all" } as const;
  const unlinked = { kind: "unlinked" } as const;
  const inA = { kind: "project", id: "a" } as const;
  const only = { ...DEFAULT_AGENT_FILTER, place: "current" as const };
  expect(isAgentFilterActive(DEFAULT_AGENT_FILTER, inA)).toBe(false);
  // Everything is in the scope "all": a kept choice filters nothing there.
  expect(isAgentFilterActive(only, all)).toBe(false);
  expect(isAgentFilterActive(only, unlinked)).toBe(true);
  expect(isAgentFilterActive(only, inA)).toBe(true);
  const mixed = [
    ...items,
    { ...task("link", "running"), projectId: "a", location: "managed" as const },
    { ...task("free", "running"), projectId: null, location: "directory" as const },
  ];
  const ids = (scope: Parameters<typeof filterTasks>[2]) => filterTasks(mixed, only, scope).map((t) => t.id);
  expect(ids(inA)).toEqual(["a1", "a2", "link"]);
  expect(ids(unlinked)).toEqual(["free"]);
  expect(ids(all)).toHaveLength(mixed.length);
  expect(filterTasks(items, { ...DEFAULT_AGENT_FILTER, profile: "codex" }, all).map((t) => t.id)).toEqual(["a2", "b2"]);
  expect(filterTasks(items, { ...DEFAULT_AGENT_FILTER, state: "attention" }, all).map((t) => t.id)).toEqual(["a1"]);
  expect(filterTasks(items, { ...DEFAULT_AGENT_FILTER, state: "running" }, all).map((t) => t.id)).toEqual(["b1"]);
  expect(filterTasks(items, { ...DEFAULT_AGENT_FILTER, state: "failed" }, all).map((t) => t.id)).toEqual(["b3"]);
});

test("chats_and_terminals_share_one_list", () => {
  const items = [
    task("cli-run", "running", 3),
    chatTask("chat-run", "running"),
    { ...chatTask("chat-wait", "waiting"), updatedMs: 9 },
    task("cli-wait", "waiting", 8),
    chatTask("chat-idle", "idle"),
    task("cli-fail", "failed", 1),
  ];
  const order = (list: typeof items) =>
    groupByUrgency(list, 10).flatMap((group) => group.items.map((item) => [group.key, item.id]));
  expect(order(items)).toEqual([
    ["attention", "cli-wait"],
    ["attention", "chat-wait"],
    ["failed", "cli-fail"],
    ["running", "cli-run"],
    ["running", "chat-run"],
    ["idle", "chat-idle"],
  ]);
  // The way it runs is no part of the order: with the two swapped every task keeps its place.
  const swapped = items.map((item) => ({ ...item, mode: item.mode === "chat" ? ("cli" as const) : ("chat" as const) }));
  expect(order(swapped)).toEqual(order(items));
});

test("three_filters_meet", () => {
  const items = [
    { ...chatTask("yes", "running"), projectId: "b", profile: "codex" },
    { ...task("tool", "running"), projectId: "b", profile: "claude" },
    { ...task("place", "running"), projectId: "a", profile: "codex" },
    { ...task("state", "review"), projectId: "b", profile: "codex" },
    { ...task("free", "running"), projectId: null, profile: "codex" },
  ];
  const inA = { kind: "project", id: "a" } as const;
  const ids = (filter: Partial<AgentFilter>) =>
    filterTasks(items, { ...DEFAULT_AGENT_FILTER, ...filter }, inA).map((item) => item.id);
  expect(ids({ place: "project:b", profile: "codex", state: "running" })).toEqual(["yes"]);
  // A chosen project is that one, whatever the scope is.
  expect(ids({ place: "project:b" })).toEqual(["yes", "tool", "state"]);
  expect(ids({ place: "unlinked", profile: "codex", state: "running" })).toEqual(["free"]);
  expect(ids({ place: "current", profile: "codex", state: "running" })).toEqual(["place"]);
  expect(ids({ place: "", profile: "codex", state: "running" })).toEqual(["yes", "place", "free"]);
  for (const place of ["project:b", "unlinked"] as const)
    expect(isAgentFilterActive({ ...DEFAULT_AGENT_FILTER, place }, { kind: "all" })).toBe(true);
});

test("counts attention and detects missing hooks of every hooked profile after 90 seconds", () => {
  expect(
    attentionCount([task("w", "waiting", 1), task("i", "idle", 1), task("f", "failed", 1), task("r", "running", 1)]),
  ).toBe(2);
  const missing = { ...task("r", "running", 0), sessionId: null, prompt: "fix it" };
  expect(hookMissing([missing], profiles, 90_000)).toBe(false);
  expect(hookMissing([missing], profiles, 90_001)).toBe(true);
  const hooked = [
    ...profiles,
    {
      id: "opencode",
      label: "opencode",
      command: "opencode",
      hooks: "opencode" as const,
      waitingPatterns: [],
      promptArg: null,
    },
    { id: "plain", label: "Plain", command: "plain", hooks: "none" as const, waitingPatterns: [], promptArg: null },
    { id: "omp", label: "omp", command: "omp", hooks: "omp" as const, waitingPatterns: [], promptArg: null },
    {
      id: "antigravity",
      label: "Antigravity",
      command: "agy",
      hooks: "antigravity" as const,
      waitingPatterns: [],
      promptArg: null,
    },
  ];
  for (const profile of ["codex", "opencode"]) {
    expect(hookMissing([{ ...missing, profile }], hooked, 91_000)).toBe(true);
  }
  // A profile without hooks never reports a session, and a reported session is enough.
  for (const profile of ["plain", "omp"]) {
    expect(hookMissing([{ ...missing, profile }], hooked, 91_000), profile).toBe(false);
  }
  expect(hookMissing([{ ...missing, profile: "opencode", sessionId: "ses_1" }], hooked, 91_000)).toBe(false);
  // Antigravity gets no prompt argument: its hooks report a session only with the first instruction
  // the user sends, whenever that is, so a launch without one is not a missing connection.
  const agy = { ...missing, profile: "antigravity" };
  expect(hookMissing([agy], hooked, 91_000)).toBe(false);
  expect(hookMissing([agy], hooked, 24 * 3600_000)).toBe(false);
  // devbox sends its first instruction once agy shows its input box, however long the folder-trust
  // question took. While it is queued, or was never sent, there is no report to miss.
  for (const delivery of ["queued", "pending", "unknown", "notSent"] as const) {
    const held = { ...agy, firstInstruction: { delivery, atMs: 1_000 } };
    expect(hookMissing([held], hooked, 24 * 3600_000)).toBe(false);
  }
  // From its delivery, it has the same 90 seconds as the others.
  const delivered = { ...agy, firstInstruction: { delivery: "delivered" as const, atMs: 500_000 } };
  expect(hookMissing([delivered], hooked, 590_000)).toBe(false);
  expect(hookMissing([delivered], hooked, 590_001)).toBe(true);
  expect(hookMissing([{ ...delivered, sessionId: "conversation" }], hooked, 590_001)).toBe(false);
  // Without one of its own (started without a prompt, or resumed), from the first instruction sent to it.
  const instructed = { ...agy, followUps: [{ atMs: 500_000, text: "fix it" }] };
  expect(hookMissing([instructed], hooked, 590_000)).toBe(false);
  expect(hookMissing([instructed], hooked, 590_001)).toBe(true);
  expect(hookMissing([{ ...instructed, sessionId: "conversation" }], hooked, 590_001)).toBe(false);
  // Without a work folder there are no hooks: nothing is missing, whatever was sent to the task.
  const hookless = { ...instructed, worktreePath: null, location: "project" as const };
  expect(hookMissing([hookless], hooked, 24 * 3600_000)).toBe(false);
  // Only Claude reports a session before a prompt: the others wait for the first one.
  for (const prompt of ["", " \n"]) {
    for (const profile of ["codex", "opencode"]) {
      expect(hookMissing([{ ...missing, profile, prompt }], hooked, 91_000)).toBe(false);
    }
    expect(hookMissing([{ ...missing, prompt }], hooked, 91_000)).toBe(true);
  }
});

test("a pi launch that has not said it is ready after 90 seconds is missing its extension", () => {
  const hooked = [
    ...profiles,
    { id: "pi", label: "pi", command: "pi", hooks: "pi" as const, waitingPatterns: [], promptArg: null },
  ];
  // pi has its session from the start, and says it is ready once per launch, prompt or not.
  const starting = { ...task("p", "running", 0), profile: "pi", prompt: "", startingSinceMs: 0 };
  expect(hookMissing([starting], hooked, 90_000)).toBe(false);
  expect(hookMissing([starting], hooked, 90_001)).toBe(true);
  expect(hookMissing([{ ...starting, prompt: "fix it" }], hooked, 90_001)).toBe(true);
  // It said so.
  expect(hookMissing([{ ...starting, startingSinceMs: null }], hooked, 91_000)).toBe(false);
  // pi asks about trust before it is ready: that is a question, not a missing extension.
  expect(hookMissing([{ ...starting, state: "waiting" }], hooked, 91_000)).toBe(false);
  // A resumed task is timed from its launch, not from when it was created.
  const resumed = { ...starting, createdMs: 0, startingSinceMs: 500_000 };
  expect(hookMissing([resumed], hooked, 590_000)).toBe(false);
  expect(hookMissing([resumed], hooked, 590_001)).toBe(true);
});

test("template only substitutes known variables and branch preview follows backend ASCII slug", () => {
  expect(
    fillTemplate("{{title}} {{branch}} {{project}} {{other}}", {
      title: "로그인",
      branch: "agent/login",
      project: "app",
    }),
  ).toBe("로그인 agent/login app {{other}}");
  expect(previewBranch("Fix login bug!", 0)).toBe("agent/fix-login-bug");
  expect(previewBranch("한글만", 1700000000000)).toBe("agent/task-1700000000");
  expect(previewBranch("x".repeat(100), 0)).toHaveLength(46);
});

test("the title slug and the branch name rule are the daemon's plan::slug and checked_slug", () => {
  expect(titleSlug("Fix login bug!")).toBe("fix-login-bug");
  expect(titleSlug("  --Fix__login  ")).toBe("fix-login");
  expect(titleSlug("한글만")).toBe("");
  expect(titleSlug("한글 and 영어")).toBe("and");
  expect(titleSlug("x".repeat(100))).toHaveLength(40);
  // A cut that lands on a hyphen drops it.
  expect(titleSlug(`${"x".repeat(39)} y`)).toBe("x".repeat(39));
  for (const ok of ["fix", "fix-login", "v2", "0", "a-b-c", "x".repeat(40)]) expect(branchNameProblem(ok)).toBeNull();
  for (const bad of ["", "Fix", "fix login", "fix--login", "-fix", "fix-", "fix_login", "fix/login", "agent/fix"])
    expect(branchNameProblem(bad), bad).toContain("영문 소문자");
  for (const bad of ["fix.lock", "../escape", "가나다", "fix\n"]) expect(branchNameProblem(bad), bad).not.toBeNull();
  expect(branchNameProblem("x".repeat(41))).toContain("40자");
  // The hyphen rule is said in full: not at either end, and not twice in a row.
  for (const bad of ["-fix", "fix-", "fix--login"])
    expect(branchNameProblem(bad), bad).toContain("하이픈은 처음이나 끝에 쓸 수 없고 연달아 쓸 수도 없습니다.");
  // What the dialog fills in from a title always passes the rule the daemon applies again.
  for (const title of ["Fix login", "A  B", "a-b", "--x--", "αβγ x", `${"x".repeat(60)} y`, "Ünïcode Fix", "1"])
    expect(branchNameProblem(titleSlug(title)), title).toBeNull();
});

test("failure reasons display session loss, external kill, exit and setup", () => {
  expect(failureLabel("session_lost")).toContain("WSL");
  expect(failureLabel("killed:9")).toContain("외부");
  expect(failureLabel("exit:2")).toContain("2");
  expect(failureLabel("setup:1")).toContain("준비");
  // The tool opened another conversation than the task's: what happened, and what to do.
  expect(failureLabel("session_mismatch")).toBe(
    "도구가 이 작업의 대화가 아닌 다른 대화를 열었습니다. 이 작업은 처음 대화만 따르므로, 이어 가려면 [같은 지시로 새 작업]으로 다시 시작하세요.",
  );
  expect(failureLabel("copy_failed:exists:.env.local")).toContain(".env.local");
  expect(failureLabel("copy_failed:exists:.env.local")).toContain("[agent] copy");
  expect(failureLabel("copy_failed:unsafe_path")).toContain("심볼릭 링크");
  expect(failureLabel("resume_failed")).toBe("에이전트 작업이 실패했습니다");
  expect(failureLabel(null)).toBe("에이전트 작업이 실패했습니다");
});

test.each([
  ["branch_exists", "worktree"],
  ["worktree_add_partial", "worktree"],
  ["preparation_failed", "worktree"],
  ["copy_failed:exists:.env", "worktree"],
  ["setup:1", "project"],
  [null, "project"],
])("a project task with a base branch and the reason %s is repeated as %s", (reason, kind) => {
  expect(repeatKind({ location: "project", baseBranch: "main", reason })).toBe(kind);
});

test("any other task is repeated where it was", () => {
  expect(repeatKind({ location: "project", baseBranch: null, reason: "preparation_failed" })).toBe("project");
  for (const location of ["worktree", "directory", "managed"] as const)
    expect(repeatKind({ location, baseBranch: "main", reason: "branch_exists" })).toBe(location);
});

test("a conversation connects no hooks, so none is missing", () => {
  expect(hookMissing([chatTask("c", "running")], profiles, 100_000)).toBe(false);
  expect(hookMissing([{ ...chatTask("c", "running"), mode: "cli" }], profiles, 100_000)).toBe(true);
});

test("why a conversation failed is worded for a conversation", () => {
  expect(failureLabel("session_lost", true)).toBe("답변 중에 도구가 종료되었습니다");
  expect(failureLabel("start_failed", true)).toBe("대화를 시작하지 못했습니다");
  expect(failureLabel("open_failed", true)).toBe("대화를 시작하지 못했습니다");
  expect(failureLabel("setup:2", true)).toBe("준비 명령이 실패했습니다");
  expect(failureLabel("session_lost")).toBe("WSL이 멈춰 세션이 끊겼습니다");
});

describe("attentionNote", () => {
  const noteOf = (kind: string, message: string) =>
    attentionNote({ ...chatTask("a"), attention: { kind, message, atMs: 1 } });

  test.each([
    ["`renew()`가 **끝난 시각**을 읽습니다", "renew()가 끝난 시각을 읽습니다"],
    ["## [결과](https://a.test/x)", "결과"],
    ["- 하나를 고쳤습니다", "하나를 고쳤습니다"],
    ["2 * 3 = 6, a_b_c", "2 * 3 = 6, a_b_c"],
  ])("an answer is read without its marks: %s", (message, text) => {
    expect(noteOf("idle", message)).toBe(text);
  });

  // The daemon cuts a long first line, also between two marks.
  test.each([
    ["고친 곳은 **굵은 글… (생략)", "고친 곳은 굵은 글… (생략)"],
    ["고친 곳은 `src/a.ts… (생략)", "고친 곳은 src/a.ts… (생략)"],
    ["자세한 것은 [문서](https://a.te… (생략)", "자세한 것은 문서… (생략)"],
  ])("one that was cut in a mark as well: %s", (message, text) => {
    expect(noteOf("idle", message)).toBe(text);
  });

  test("what is no answer stays as it is: a command is read as it will run", () => {
    const command = "명령 실행을 승인해 주세요: rm -- **/*.log `pwd`";
    expect(noteOf("input", command)).toBe(command);
    expect(noteOf("failed", "답변을 끝내지 못했습니다: *x*")).toBe("답변을 끝내지 못했습니다: *x*");
  });

  test("one of marks alone is not left out", () => {
    expect(noteOf("idle", "---")).toBe("---");
  });

  test("the words of the state itself are none", () => {
    expect(noteOf("idle", "다음 지시를 기다립니다")).toBeUndefined();
    expect(attentionNote(chatTask("a"))).toBeUndefined();
  });
});

import type { ChatFileChange, ChatItemBody, NoticeCode } from "../../../rpc/gen/rpc";
import { conversation } from "../test-fixtures";
import {
  changeText,
  failureText,
  noticeText,
  openTail,
  pausedText,
  rowName,
  startAgain,
  stateLine,
  statusText,
  TAIL,
} from "./chatText";

test.each<[ChatFileChange, string]>([
  [{ type: "add" }, "추가"],
  [{ type: "edit" }, "수정"],
  [{ type: "write" }, "쓰기"],
  [{ type: "delete" }, "삭제"],
  [{ type: "move", to: "b/c.ts" }, "이동 → b/c.ts"],
])("a file change %o is worded", (change, text) => {
  expect(changeText(change)).toBe(text);
});

test.each<[NoticeCode, string]>([
  ["tool", "글"],
  ["newConversation", "도구에 이전 대화가 없어 새 대화로 시작했습니다"],
  ["startedByTool", "도구가 스스로 시작함"],
  ["toolEnded", "답변 중에 도구가 종료되었습니다"],
  ["outputLost", "Devbox가 꺼져 있는 동안의 출력 일부를 저장하지 못했습니다"],
  ["lineTooLong", "너무 긴 출력 한 줄을 건너뛰었습니다"],
  ["unknownRequest", "도구가 보낸 요청을 지원하지 않아 거절했습니다: 글"],
  ["turnFailed", "답변을 끝내지 못했습니다: 글"],
  ["retrying", "다시 시도하는 중: 글"],
  ["endedQuietly", "도구가 끝을 알리지 않아, 조용해진 뒤 끝난 것으로 보았습니다"],
  ["turnStopped", "답변을 중단했습니다"],
  ["requestLost", "도구가 기다리는 요청을 확인하지 못했습니다. 중단한 뒤 다시 지시하세요"],
  ["interruptFailed", "중단하지 못했습니다"],
  ["compactFailed", "문맥을 압축하지 못했습니다: 글"],
  ["delegationOff", "새 대화로 열려 작업 위임을 껐습니다"],
  ["askerRefused", "다른 프로그램이 위임 도구를 부르려 해서 막았습니다"],
  ["delegationVersion", "이 도구 버전에서는 작업 위임을 확인하지 못해 껐습니다"],
  ["idleStopOff", "이 도구의 대화를 다시 열지 못해, 쉬는 대화의 도구를 자동으로 끝내지 않습니다"],
  ["importCut", "대화가 길어 앞부분은 가져오지 않았습니다"],
])("notice %s is worded", (code, text) => {
  expect(noticeText({ kind: "notice", level: "info", code, text: "글" })).toBe(text);
});

test("a notice without words of the tool ends at ours, and an unknown code is the tool's words", () => {
  const notice = (code: string, text: string) =>
    noticeText({ kind: "notice", level: "info", code: code as NoticeCode, text });
  expect(notice("turnFailed", "")).toBe("답변을 끝내지 못했습니다");
  expect(notice("importUnreadable", "3")).toBe("대화 항목 3개를 읽지 못했습니다");
  expect(notice("tool", "")).toBe("알림");
  expect(notice("later", "새 알림")).toBe("새 알림");
  expect(notice("later", "")).toBe("알림");
});

test("the end of a long open text starts at a line, or else at a character", () => {
  expect(openTail("짧은 글")).toEqual({ text: "짧은 글", cut: false });
  const lines = `${"a".repeat(99)}\n`.repeat(1000);
  const end = openTail(lines);
  expect(end.cut).toBe(true);
  expect(end.text.length).toBeLessThanOrEqual(TAIL);
  expect(end.text.startsWith("a".repeat(99))).toBe(true);
  expect(lines.endsWith(end.text)).toBe(true);
  // One line, and a pair of code units across the cut.
  const long = `😀${"b".repeat(TAIL - 1)}`;
  expect(openTail(long).text).toBe("b".repeat(TAIL - 1));
  // The only break ends the text: what stands before it is shown, not nothing.
  expect(openTail(`${"c".repeat(TAIL + 5)}\n`).text).toHaveLength(TAIL);
});

const output = { text: "", leftOut: 0 };
test.each<[string, ChatItemBody]>([
  ["나", { kind: "user", text: "" }],
  ["Codex", { kind: "answer", text: "", questions: [] }],
  ["생각", { kind: "thinking", text: "" }],
  ["계획", { kind: "plan", text: "" }],
  ["명령", { kind: "command", command: "ls", output, status: "done" }],
  ["파일 변경", { kind: "files", files: [], more: 0, status: "done" }],
  ["도구 사용", { kind: "tool", name: "search", input: "", output, status: "done" }],
  [
    "승인 요청",
    {
      kind: "request",
      id: "q",
      ask: { type: "permission", action: "command", subject: "ls", files: [] },
      answers: [],
      complete: true,
      state: { type: "open" },
    },
  ],
  [
    "질문",
    {
      kind: "request",
      id: "q",
      ask: { type: "question", text: "?", fields: [] },
      answers: [],
      complete: true,
      state: { type: "open" },
    },
  ],
  ["문맥 압축", { kind: "compaction", status: "done" }],
  ["준비 명령", { kind: "preparation", output, status: "done" }],
  ["알림", { kind: "notice", level: "info", code: "tool", text: "" }],
  ["표시하지 않는 항목", { kind: "hidden", name: "x" }],
])("a row is named %s", (name, body) => {
  expect(rowName(body, "Codex")).toBe(name);
});

test("settings the tool did not take can be chosen anew, also in a popout", () => {
  const failure = { type: "open" as const, why: { type: "otherSettings" as const } };
  const next = "모델이나 권한을 다시 고른 뒤 [재연결]을 누르세요.";
  for (const popout of [false, true]) expect(failureText(failure, "Codex", popout).next).toBe(next);
  expect(startAgain(failure)).toBe(true);
});

test.each([
  [
    "a tool's option that allows and is called like our refusal",
    "0",
    "도구의 단추로 답함: 거절 (거절이라고 밝히지 않은 답)",
  ],
  ["a tool's option that refuses", "1", "도구의 단추로 거절함: Never"],
  ["ours", undefined, "거절함"],
])("whose button answered is told: %s", (_, value, line) => {
  const body: Extract<ChatItemBody, { kind: "request" }> = {
    kind: "request",
    id: "q",
    ask: { type: "permission", action: "command", subject: "ls", files: [] },
    answers: ["refuse"],
    options: [
      { value: "0", label: "거절", refuses: false },
      { value: "1", label: "Never", refuses: true },
    ],
    complete: true,
    state: {
      type: "answered",
      answer: value
        ? { type: "fields", fields: [{ name: "option", values: [value] }] }
        : { type: "choice", choice: "refuse" },
    },
  };
  expect(stateLine(body)).toBe(line);
});

test("of a tool the user registered the folder waits, not settings nobody knows of", () => {
  expect(pausedText("trust", "registered:goose")).toBe("이 폴더에서 이 도구를 쓸지 확인해야 이어 갑니다");
  expect(pausedText("trust", "codex")).toBe("폴더의 도구 설정을 확인해야 이어 갑니다");
});

test("who is not signed in to a tool the user registered is told in words that fit any tool", () => {
  const failed = (tool: string) => {
    const chat = conversation("c", { tool, failure: { type: "open", why: { type: "signIn" } } });
    const status = { row: 5, actions: [], primary: undefined } as unknown as Parameters<typeof statusText>[0];
    return statusText(status, { chat, reason: null, tool: "Goose", preparing: false });
  };
  expect(failed("registered:goose")).toEqual({
    title: "Goose에 로그인하지 않았습니다",
    next: "터미널에서 이 도구에 로그인한 뒤 다시 시도해 주세요.",
  });
  expect(failed("codex")!.next).toBe("새 터미널에서 로그인한 뒤 [재연결]을 누르세요.");
});

test("a popout cannot assume a host without a reply never started", () => {
  const chat = conversation("c", {
    process: "unknown",
    needsNewTask: true,
    failure: { type: "start", text: "도구의 응답을 기다리다 시간이 지났습니다." },
  });
  const status: Parameters<typeof statusText>[0] = {
    row: 4,
    actions: ["newTask"],
    primary: "status",
    compose: { state: "locked", how: "send" },
  };
  const words = statusText(status, { chat, reason: "start_failed", tool: "Codex", preparing: false, popout: true });
  expect(words?.title).toBe("대화가 시작됐는지 확인할 수 없습니다");
  expect(words?.text).toBe("도구의 응답을 기다리다 시간이 지났습니다.");
  expect(words?.next).toContain("먼저 작업 상태를 확인하세요. [주 창에서 열기]");
  expect(words?.next).not.toContain("재연결");
});

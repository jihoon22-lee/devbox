import type { ChatFileChange, NoticeCode } from "../../../rpc/gen/rpc";
import { changeText, noticeText, openTail, TAIL } from "./chatText";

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
  ["startedByTool", "도구가 스스로 시작했습니다"],
  ["toolEnded", "도구가 답변 중에 종료되었습니다"],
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
  ["idleStopOff", "이 도구의 대화를 다시 열지 못해, 쉬는 대화의 도구를 자동으로 끝내지 않습니다"],
])("notice %s is worded", (code, text) => {
  expect(noticeText({ kind: "notice", level: "info", code, text: "글" })).toBe(text);
});

test("a notice without words of the tool ends at ours, and an unknown code is the tool's words", () => {
  const notice = (code: string, text: string) =>
    noticeText({ kind: "notice", level: "info", code: code as NoticeCode, text });
  expect(notice("turnFailed", "")).toBe("답변을 끝내지 못했습니다");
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

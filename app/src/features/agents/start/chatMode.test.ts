import type { ChatSupport } from "../../../rpc/gen/rpc";
import { chatReady } from "../test-fixtures";
import { blocksStart, firstMode, rightsText } from "./chatMode";

const sandbox = (rights: boolean) => chatReady({ ignored: [{ name: "--sandbox", rights }] });

test.each([
  ["ready", chatReady(), "chat", false],
  ["an ignored option about something else", sandbox(false), "chat", false],
  ["an ignored option about rights", sandbox(true), "cli", false],
  ["a command that cannot be read", chatReady({ ignored: null }), "cli", false],
  ["unsupported", { state: "unsupported" }, "cli", true],
  ["missing", { state: "missing", command: "codex" }, "chat", true],
  ["old", { state: "old", version: "0.1", needs: "0.2" }, "chat", true],
  ["signed out", { state: "signIn" }, "chat", true],
  ["failed", { state: "failed", message: "boom" }, "chat", true],
] satisfies [string, ChatSupport, string, boolean][])("%s", (_, support, first, blocks) => {
  expect(firstMode(support, false)).toBe(first);
  expect(blocksStart("chat", support)).toBe(blocks);
  expect(blocksStart("cli", support)).toBe(false);
});

test("an answer still to come chooses nothing, and a question that failed chooses the terminal", () => {
  expect(firstMode(undefined, false)).toBeUndefined();
  expect(firstMode(undefined, true)).toBe("cli");
  expect(blocksStart("chat", undefined)).toBe(false);
});

test("a tool the user registered keeps the permissions of its own settings, and that is said", () => {
  const own = "이 도구의 권한은 도구 자신의 설정을 따릅니다. Devbox는 도구가 묻는 것만 보입니다.";
  expect(rightsText(chatReady(), "none")).toBe(own);
  expect(rightsText(chatReady(), "codex")).toBeUndefined();
});

test("that Pi runs without asking is said before a conversation is started, whatever its command names", () => {
  const words = "Pi에는 실행 전에 묻는 방식이 없습니다. 이 PC의 파일과 네트워크를 묻지 않고 씁니다.";
  for (const ignored of [[], [{ name: "--print", rights: false }], null])
    expect(rightsText(chatReady({ ignored }), "pi")).toBe(words);
});

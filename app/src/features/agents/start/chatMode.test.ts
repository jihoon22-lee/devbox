import type { ChatSupport } from "../../../rpc/gen/rpc";
import { chatReady } from "../test-fixtures";
import { blocksStart, firstMode } from "./chatMode";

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

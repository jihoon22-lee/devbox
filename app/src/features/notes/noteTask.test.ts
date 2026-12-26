import { expect, test } from "vitest";
import { noteTaskInfo, noteTaskPrompt } from "./noteTask";

test("selected text wins, otherwise the whole note is used", () => {
  expect(noteTaskPrompt("whole note", "selection")).toEqual({ prompt: "selection", truncated: false });
  expect(noteTaskPrompt("whole note", "")).toEqual({ prompt: "whole note", truncated: false });
});
test("the 64 KiB prompt bound keeps UTF-8 characters whole and reports truncation", () => {
  const result = noteTaskPrompt("한🙂".repeat(20000), "");
  expect(new TextEncoder().encode(result.prompt).length).toBeLessThanOrEqual(65536);
  expect(result.prompt).not.toContain("\uFFFD");
  expect(result.truncated).toBe(true);
});

test("which part of the note goes along, and the line it was cut in", () => {
  const line = `${"가".repeat(99)}\n`;
  const bytes = new TextEncoder().encode(line).length;
  const long = `${line.repeat(400)}끝`;
  // The limit falls into this line.
  const cut = { line: Math.floor(65536 / bytes) + 1, lines: 401 };
  expect(noteTaskInfo("장애", "글", "")).toEqual({ title: "장애", whole: true });
  expect(noteTaskInfo("장애", long, "")).toEqual({ title: "장애", whole: true, cut });
  expect(noteTaskInfo("장애", long, "고른 글")).toEqual({ title: "장애", whole: false });
  // The lines are those of the selected text.
  expect(noteTaskInfo("장애", `${long}\n더\n더`, long)).toEqual({ title: "장애", whole: false, cut });
  // Cut right behind a line break: that line is the last one with anything in it.
  const even = `${"a".repeat(1023)}\n`;
  expect(noteTaskInfo("장애", even.repeat(70), "").cut).toEqual({ line: 64, lines: 71 });
});

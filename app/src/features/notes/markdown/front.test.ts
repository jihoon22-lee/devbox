import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "./front";

const awkward = (name: string) =>
  readFileSync(resolve(__dirname, "../../../../../crates/notes/tests/fixtures/awkward", name), "utf8");
const doc = (text: string) => Text.of(text.split(/\r\n?|\n/));

test.each([
  // The daemon's values (frontmatter.rs) plus the line break after the closing fence.
  ["front.md", 34 + 1],
  ["front-open.md", 0],
  ["empty.md", 0],
])("%s", (name, expected) => {
  expect(frontEnd(doc(awkward(name)))).toBe(expected);
});

test.each([
  ["---", 0],
  ["---\n", 0],
  ["---\n---", 7],
  ["---\n---\n", 8],
  ["---\ntitle: x\n---", 16],
  ["---\n---not-a-fence\nbody", 0],
  [" ---\n---\n", 0],
  ["\n\n\n", 0],
  ["본문\n---\n", 0],
])("%j", (text, expected) => {
  expect(frontEnd(doc(text))).toBe(expected);
});

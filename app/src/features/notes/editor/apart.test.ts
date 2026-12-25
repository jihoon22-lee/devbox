/** Where a blank line is missing around new text. That it is put in, and undone with the text, is in the browser's test. */
import { expect, test } from "vitest";
import { inLine, open } from "../blocks/test-notes";
import { missing } from "./apart";

/** The note with `+` where a blank line would go in; the cursor is behind the new text. */
function parted(marked: string): string {
  const state = open(marked);
  const { above, below } = missing(state, state.selection.main.head) ?? {};
  const note = state.doc.toString();
  const at = [above, below].filter((pos) => typeof pos === "number");
  return inLine([0, ...at].map((from, index) => note.slice(from, at[index])).join("+"));
}

test.each([
  ["- 가⏎글¦⏎다음", "- 가+⏎글⏎다음"],
  ["> 가⏎글¦", "> 가+⏎글"],
  ["| a |⏎|---|⏎글¦⏎", "| a |⏎|---|+⏎글⏎"],
  ["가⏎글¦⏎2. 나", "가⏎글⏎+2. 나"],
  ["가⏎글¦⏎---", "가⏎글⏎+---"],
  // First from the list above. Only then is the item below one that the text would take in.
  ["1. 가⏎글¦⏎2. 나", "1. 가+⏎글⏎2. 나"],
  ["1. 가⏎⏎글¦⏎2. 나", "1. 가⏎⏎글⏎+2. 나"],
])("new text is parted: %s", (marked, wanted) => {
  expect(parted(marked)).toBe(wanted);
});

test.each([
  "```py⏎a = 1⏎b¦⏎# 주석⏎```",
  "```py⏎글¦⏎    return 1⏎```",
  "~~~⏎가⏎글¦⏎===⏎~~~",
  "```⏎열린 울타리⏎글¦⏎- 가",
  "- 가⏎⏎  ```⏎  코드⏎글¦⏎  # 가⏎  ```",
  "<pre>⏎글¦⏎- 가⏎</pre>",
  "<div>⏎글¦⏎# 가⏎</div>",
  "<!--⏎글¦⏎- 가⏎-->",
  "---⏎a: 1⏎글¦⏎- b⏎---⏎",
])("nothing comes into code, HTML and the front matter: %s", (marked) => {
  expect(parted(marked)).toBe(marked.replace("¦", ""));
});

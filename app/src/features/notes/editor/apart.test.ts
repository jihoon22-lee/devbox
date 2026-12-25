/** Where a blank line is missing around new text. That it is put in, and undone with the text, is in the browser's test. */
import { undo } from "@codemirror/commands";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test } from "vitest";
import { inLine, open } from "../blocks/test-notes";
import { apart, missing } from "./apart";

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

function watch(note: string) {
  return new EditorView({ state: open(note).update({ effects: StateEffect.appendConfig.of(apart) }).state });
}

test("deleting the watched line leaves the earlier continuation alone", async () => {
  const view = watch("- 가⏎이어진 글⏎¦");
  try {
    view.dispatch(view.state.replaceSelection("2"), { userEvent: "input.type" });
    for (let i = 0; i < 2; i++) {
      await Promise.resolve();
      const to = view.state.doc.length;
      view.dispatch({ changes: { from: to - 1, to }, userEvent: "delete.backward" });
    }
    await Promise.resolve();
    expect(inLine(view.state.doc.toString())).toBe("- 가⏎이어진 글");
    expect(view.state.selection.main.head).toBe(view.state.doc.length);
  } finally {
    view.destroy();
  }
});

test.each(["- a\n- b", "100. a\n101. b"])(
  "a pasted list leaves a gap before indented code, undone with the paste: %s",
  async (list) => {
    const view = watch("¦⏎    return 1");
    try {
      const before = view.state.doc;
      expect(syntaxTree(view.state).topNode.lastChild?.name).toBe("CodeBlock");
      view.dispatch(view.state.replaceSelection(list), { userEvent: "input.paste" });
      await Promise.resolve();
      await Promise.resolve();
      expect(view.state.doc.toString()).toBe(`${list}\n\n    return 1`);
      expect(view.state.selection.main.head).toBe(list.length);
      // Four spaces still nest under a two-column bullet in Markdown. A wider marker ends the list.
      const last = ensureSyntaxTree(view.state, view.state.doc.length, 5000)?.topNode.lastChild;
      if (list.startsWith("-")) {
        expect(last?.lastChild?.lastChild?.name).toBe("Paragraph");
        expect(last?.lastChild?.lastChild?.from).toBeGreaterThan(list.length);
      } else expect(last?.name).toBe("CodeBlock");
      undo(view);
      expect(view.state.doc.eq(before)).toBe(true);
    } finally {
      view.destroy();
    }
  },
);

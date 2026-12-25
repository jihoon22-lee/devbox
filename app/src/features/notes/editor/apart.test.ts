/** Where a blank line is missing around new text. That it is put in, and undone with the text, is in the browser's test. */
import { redo, redoDepth, undo } from "@codemirror/commands";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { EditorState, StateEffect } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { documentExtensions } from "../../documents/editorExtensions";
import { withLayer } from "../../documents/editorLayer";
import { bringIn } from "../../documents/outsideText";
import { inLine, open } from "../blocks/test-notes";
import { noteLanguage } from "../markdown/language";
import { apart, missing } from "./apart";
import { editLayer } from "./index";

const language = await noteLanguage();
function note(marked: string) {
  const state = EditorState.create({
    doc: marked.replace("¦", ""),
    selection: { anchor: marked.indexOf("¦") },
    extensions: [documentExtensions({ edit() {}, save() {} }, false, "글"), language],
  });
  ensureSyntaxTree(state, state.doc.length, 5_000);
  return new EditorView({ state: withLayer(state.update({}).state, editLayer), parent: document.body });
}

test.each([
  ["Enter", "- [x] keep me\n- [ ] ¦ ", "- [x] keep me\n "],
  ["Enter", "paragraph\n- [ ] ¦ ", "paragraph\n "],
  ["Enter", "- [ ] ¦ ", " "],
  ["Enter", "> keep\n> - [ ] ¦ ", "> keep\n>  "],
  ["Enter", "1. keep\n2. [ ] ¦ ", "1. keep\n2. [ ] \n3. [ ]  "],
  ["Enter", "1. keep\n2. ¦ ", "1. keep\n "],
  ["Enter", "- parent\n  - [ ] ¦ ", "- parent\n-  "],
  ["Enter", "keep\n> ¦ ", "keep\n>\n>  "],
  ["Enter", "keep\n- [x] ¦task", "keep\n- [ ] \n- [x] task"],
  ["Enter", "- first\n\n- [x] ¦done", "- first\n\n- [ ] \n\n- [x] done"],
  ["Enter", "1. first\n\n2. [x] ¦done", "1. first\n\n2. [ ] \n\n3. [x] done"],
  ["Enter", "- first\n\n- ## ¦topic", "- first\n\n- \n\n- ## topic"],
  ["Enter", "- first\n\n- [ ] ¦ ", "- first\n\n "],
  ["Backspace", "keep\n- [ ] ¦ ", "keep\n-  "],
  ["Backspace", "keep\n> ¦ ", "keep\n "],
  ["Backspace", "keep\n1. [ ] ¦ ", "keep\n1.  "],
  ["Backspace", "- parent\n  - [ ] ¦ ", "- parent\n  -  "],
])("the previous line survives %s at %s", (key, marked, expected) => {
  const view = note(marked);
  try {
    expect(runScopeHandlers(view, new KeyboardEvent("keydown", { key }), "editor")).toBe(true);
    expect(view.state.doc.toString()).toBe(expected);
    expect(undo(view)).toBe(true);
    expect(view.state.doc.toString()).toBe(marked.replace("¦", ""));
  } finally {
    view.destroy();
  }
});

test("an outside change after composition keeps its own undo and redo", async () => {
  vi.useFakeTimers();
  const view = note("첫 문단\n¦\n---\n\n끝");
  const composing = (type: string) => view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
  const drain = async () => {
    await Promise.resolve();
    await Promise.resolve();
  };
  try {
    composing("compositionstart");
    view.dispatch(view.state.replaceSelection("한"), { userEvent: "input.type.compose.start" });
    await drain();
    bringIn(view, view.state.doc.toString() + "!");
    composing("compositionend");
    vi.advanceTimersByTime(0);
    await drain();
    const apart = "첫 문단\n한\n\n---\n\n끝";
    expect(view.state.doc.toString()).toBe(apart + "!");
    expect(undo(view)).toBe(true);
    await drain();
    expect(view.state.doc.toString()).toBe(apart);
    expect(redoDepth(view.state)).toBe(1);
    expect(redo(view)).toBe(true);
    await drain();
    expect(view.state.doc.toString()).toBe(apart + "!");
    undo(view);
    undo(view);
    await drain();
    expect(view.state.doc.toString()).toBe("첫 문단\n\n---\n\n끝");
  } finally {
    view.destroy();
    vi.useRealTimers();
  }
});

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

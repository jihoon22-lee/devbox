import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { languages } from "@codemirror/language-data";
import { IterMode, type Tree, TreeFragment } from "@lezer/common";
import { highlightTree } from "@lezer/highlight";
import { expect, test, vi } from "vitest";
import { fenceStyle } from "../../../ui/code/theme";
import { noteLanguage } from "./language";
import { NoteParser } from "./reuse";

const { parser } = (await noteLanguage()).language;

function insert(tree: Tree, text: string, at: number, part: string) {
  const fragments = TreeFragment.applyChanges(TreeFragment.addTree(tree), [
    { fromA: at, toA: at, fromB: at, toB: at + part.length },
  ]);
  const next = text.slice(0, at) + part + text.slice(at);
  return { text: next, tree: parser.parse(next, fragments) };
}

test("typing preserves groups of unchanged blocks for the nested language parser to skip", () => {
  const text = "## 절\n\n글 **굵게** [[노트]]\n\n".repeat(4000);
  const tree = parser.parse(text);
  const groups = new Set<Tree>();
  tree.iterate({
    mode: IterMode.IncludeAnonymous,
    enter(node) {
      if (node.type.isAnonymous && node.tree) groups.add(node.tree);
    },
  });
  const at = text.lastIndexOf("글") + 1;
  const next = insert(tree, text, at, "한");
  let shared = 0;
  next.tree.iterate({
    mode: IterMode.IncludeAnonymous,
    enter(node) {
      if (!node.tree || !groups.has(node.tree)) return;
      shared += node.to - node.from;
      return false;
    },
  });
  expect(shared).toBeGreaterThan(at * 0.75);
});

test("typing in and around code preserves the same highlighting as parsing afresh", async () => {
  await languages.find((language) => language.name === "JSON")!.load();
  const code = '~~~json\n{"key": 12}\n~~~\n\n<div class="style">표시</div>\n\n';
  const gap = `## 절\n\n- 첫째\n- 둘째\n\n> 인용 ${"글".repeat(50)}\n\n`.repeat(500);
  const original = [code, code, code].join(gap);
  const colours = (tree: Tree) => {
    const spans: [number, number, string][] = [];
    highlightTree(tree, fenceStyle, (from, to, colour) => spans.push([from, to, colour]));
    return spans;
  };
  let note = { text: original, tree: parser.parse(original) };
  for (const at of [original.lastIndexOf("12") + 1, original.indexOf("12", code.length) + 1, 0]) {
    note = insert(note.tree, note.text, at, at ? "3" : "한글\n\n");
    const fresh = parser.parse(note.text);
    expect(note.tree.toString()).toEqual(fresh.toString());
    const highlighted = colours(note.tree);
    expect(highlighted).toEqual(colours(fresh));
    expect(highlighted.map(([a, b]) => note.text.slice(a, b))).toContain("132");
  }
});

test("a long blank gap does not create repeated or empty fragments", () => {
  const text = "\n".repeat(34000) + "하나\n\n" + "다음\n\n".repeat(9000);
  const base = markdown({ base: markdownLanguage }).language.parser;
  const original = base.parse(text);
  const parse = vi.spyOn(base, "createParse");
  const parser = new NoteParser(base);
  parser.parse(text, TreeFragment.addTree(original));
  const pieces = parse.mock.calls[0]![1];
  expect(pieces.every((piece) => piece.to > piece.from)).toBe(true);
  expect(pieces.map((piece) => piece.from)).toEqual([0, ...pieces.slice(0, -1).map((piece) => piece.to)]);
});

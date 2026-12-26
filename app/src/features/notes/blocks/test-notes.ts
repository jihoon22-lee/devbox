/** Notes for the tests of the block commands. `⏎` is a line break, `⇥` a tab, `¦` the cursor. */
import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { history, undo, undoDepth } from "@codemirror/commands";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { noteLanguage } from "../markdown/language";
import type { Planned } from "./plan";
import { type Unit, unitAt } from "./unit";

const FIXTURES = resolve(__dirname, "../../../../../crates/notes/tests/fixtures");
export const neighbours: { blocks: Record<string, string>; joined: Record<string, string[]> } = JSON.parse(
  readFileSync(resolve(FIXTURES, "neighbours.json"), "utf8"),
);
/** The texts of `awkward/` as the editor has them. */
export const awkward = readdirSync(resolve(FIXTURES, "awkward"))
  .filter((name) => name.endsWith(".md"))
  .map((name): [string, string] => {
    const text = readFileSync(resolve(FIXTURES, "awkward", name), "utf8");
    return [name, text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n")];
  });

const language = await noteLanguage();
export const lines = (text: string) => text.replaceAll("⏎", "\n").replaceAll("⇥", "\t");
export const inLine = (text: string) => text.replaceAll("\n", "⏎").replaceAll("\t", "⇥");

/** The note with its cursor at `¦`, or at the start; two of them are a selection. */
export function open(marked: string): EditorState {
  const parts = lines(marked).split("¦");
  const [before = "", inside = ""] = parts;
  const [anchor, head] = [parts.length > 1 ? before.length : 0, before.length + (parts.length > 2 ? inside.length : 0)];
  const state = EditorState.create({
    doc: parts.join(""),
    selection: { anchor, head: parts.length > 1 ? head : anchor },
    extensions: [language, history()],
  });
  ensureSyntaxTree(state, state.doc.length, 10_000);
  // The state takes its tree with the next transaction.
  return state.update({}).state;
}

/** The block at the cursor, or the one that `needle` is in. */
export function blockIn(state: EditorState, needle?: string): Unit {
  const at = needle === undefined ? state.selection.main.head : state.doc.toString().indexOf(lines(needle));
  const unit = unitAt(state, at, 10_000);
  if (!unit || unit === "unread" || at < 0) throw new Error(`No block at ${needle ?? "the cursor"}`);
  return unit;
}

/** The note after a command with its cursor, or why nothing was done. One undo has given back the note as it was. */
export function after(state: EditorState, planned: Planned): string {
  if ("refused" in planned) return planned.refused;
  const tr = state.update(planned.spec);
  if (undoDepth(tr.state) !== undoDepth(state) + 1) throw new Error("Not one step to undo");
  let back = tr.state;
  undo({ state: back, dispatch: (undone) => (back = undone.state) });
  if (!back.doc.eq(state.doc)) throw new Error("The undo does not give back the note");
  const text = tr.newDoc.toString();
  const { from, to, empty } = tr.newSelection.main;
  return inLine(`${text.slice(0, from)}¦${empty ? "" : `${text.slice(from, to)}¦`}${text.slice(to)}`);
}

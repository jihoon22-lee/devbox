import {
  acceptCompletion,
  CompletionContext,
  closeBrackets,
  currentCompletions,
  insertBracket,
  startCompletion,
} from "@codemirror/autocomplete";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, test, vi } from "vitest";
import { rank, wikiCompletion, wikiSource } from "./wikiComplete";

// jsdom has no layout: what CodeMirror asks of a range.
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

test("title or stem prefix first, then a folder match, then a substring", () => {
  const items = rank("da", [
    { path: "daily/2026-10-21.md", title: "" },
    { path: "data.md", title: "Data" },
    { path: "x/adam.md", title: "Adam" },
  ]);
  expect(items.map((i) => i.label)).toEqual(["data", "2026-10-21", "adam"]);
});

test("a folder-name match outranks a substring match even when the substring sorts first", () => {
  const items = rank("da", [
    { path: "x/adam.md", title: "" },
    { path: "daily/zz.md", title: "" },
  ]);
  expect(items.map((i) => i.label)).toEqual(["zz", "adam"]);
});

test("a note in the same folder as the current note ranks above other substring matches", () => {
  const items = rank(
    "an",
    [
      { path: "z/plan.md", title: "" },
      { path: "work/scan.md", title: "" },
    ],
    "work/today.md",
  );
  expect(items.map((i) => i.label)).toEqual(["scan", "plan"]);
});

test("a stem shared by two notes is completed with its vault path; folders and non-matches are left out", () => {
  const items = rank("x", [
    { path: "a/x.md", title: "" },
    { path: "b/x.md", title: "" },
    { path: "other.md", title: "" },
  ]);
  expect(items.map((i) => i.label)).toEqual(["a/x", "b/x"]);
});

test("the completion source answers only inside an open [[ and inserts the closing brackets", async () => {
  const notes = [{ path: "data.md", title: "Data" }];
  const source = wikiSource(
    () => notes,
    () => null,
  );
  const at = (doc: string) => source(new CompletionContext(EditorState.create({ doc }), doc.length, true));
  expect(await at("see da")).toBeNull();
  expect(await at("see [[x]] da")).toBeNull();
  const result = await at("see [[da");
  expect(result?.from).toBe(6);
  expect(result?.options.map((o) => [o.label, o.apply])).toEqual([["data", "data]]"]]);
});

test.each([
  ["closeBrackets already wrote ]]", true],
  ["typed without ]]", false],
])("choosing a note leaves one ]] and the cursor after it: %s", async (_name, bracketed) => {
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      extensions: [
        closeBrackets(),
        wikiCompletion(
          () => [{ path: "배포 절차.md", title: "배포 절차" }],
          () => null,
        ),
      ],
    }),
  });
  const type = (text: string) => view.dispatch(view.state.replaceSelection(text), { userEvent: "input.type" });
  if (bracketed) for (const bracket of ["[", "["]) view.dispatch(insertBracket(view.state, bracket)!);
  else type("[[");
  type("배포");
  expect(view.state.doc.toString()).toBe(bracketed ? "[[배포]]" : "[[배포");
  startCompletion(view);
  await vi.waitFor(() => expect(currentCompletions(view.state)).toHaveLength(1));
  // A list that just opened takes no Enter.
  await new Promise((done) => setTimeout(done, 100));
  expect(acceptCompletion(view)).toBe(true);
  expect(view.state.doc.toString()).toBe("[[배포 절차]]");
  expect(view.state.selection.main.head).toBe("[[배포 절차]]".length);
  view.destroy();
});

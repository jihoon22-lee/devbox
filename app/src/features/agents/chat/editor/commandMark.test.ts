import { history, redo, undo } from "@codemirror/commands";
import { Compartment, EditorState, type StateCommand, type TransactionSpec } from "@codemirror/state";
import { appendLast, draftOf, type Mark, useDrafts } from "../../detail/drafts";
import { commandMark, commandMarks, commandNames, markWhole, setMark } from "./commandMark";

const typed: Mark = { origin: "typed" };
const outside: Mark = { origin: "outside" };
const review: Mark = { name: "review", origin: "typed" };
const late: Mark = { ...review, late: true };

/** An editor without its screen. Each letter is an undo step of its own. */
function editor(names = ["review", "usage", "rename"], text = "", mark = typed) {
  const list = new Compartment();
  let state = EditorState.create({
    doc: text,
    selection: { anchor: text.length },
    extensions: [commandMarks(mark), list.of(commandNames.of(names)), history({ newGroupDelay: 0 })],
  });
  const does = (spec: TransactionSpec) => {
    state = state.update(spec).state;
  };
  const insert = (text: string, userEvent: string) => does({ ...state.replaceSelection(text), userEvent });
  const run = (command: StateCommand) =>
    command({
      state,
      dispatch: (tr) => {
        state = tr.state;
      },
    });
  return {
    type(text: string) {
      for (const letter of text) insert(letter, "input.type");
    },
    compose: (text: string) => insert(text, "input.type.compose"),
    paste: (text: string) => insert(text, "input.paste"),
    drop: (from: number, text: string) => does({ changes: { from, insert: text }, userEvent: "input.drop" }),
    erase: (from: number, to: number) => does({ changes: { from, to }, userEvent: "delete.backward" }),
    go: (anchor: number) => does({ selection: { anchor } }),
    does,
    list: (names: string[]) => does({ effects: list.reconfigure(commandNames.of(names)) }),
    undo: () => run(undo),
    redo: () => run(redo),
    text: () => state.doc.toString(),
    mark: () => state.field(commandMark),
    state: () => state,
  };
}
test("a typed name gets its mark with the space or the line break behind it", () => {
  for (const end of [" ", "\n"]) {
    const box = editor();
    box.type("/review");
    expect(box.mark()).toEqual(typed);
    box.type(`${end}a`);
    expect(box.mark()).toEqual(review);
  }
  const composed = editor(["검토"]);
  composed.type("/");
  composed.compose("검토");
  composed.type(" ");
  expect(composed.mark()).toEqual({ name: "검토", origin: "typed" });
});

test("a name is the whole first word, letter by letter", () => {
  for (const text of ["/reviewer ", "/Review ", "/unknown ", " /review ", "글 /review ", "\n/review "]) {
    const box = editor();
    box.type(text);
    expect(box.mark()).toEqual(typed);
  }
});

test("the mark goes when the name changes and comes back with it", () => {
  const box = editor();
  box.type("/review ");
  box.erase(5, 7);
  expect(box.mark()).toEqual(typed);
  box.go(5);
  box.type("ew");
  expect(box.text()).toBe("/review ");
  expect(box.mark()).toEqual(review);
  // The space alone does not make it another name.
  box.erase(7, 8);
  expect(box.mark()).toEqual(review);
});

test("a pasted or dropped first word gets no mark, whatever is typed behind it", () => {
  const box = editor();
  box.paste("/review ");
  expect(box.mark()).toEqual(outside);
  box.type("더 쓴 글 ");
  box.erase(8, 9);
  expect(box.mark()).toEqual(outside);
  // Until it is gone: what is typed then is the user's own.
  box.erase(0, box.text().length);
  expect(box.mark()).toEqual(typed);
  box.type("/review ");
  expect(box.mark()).toEqual(review);

  const half = editor();
  half.type("/rev");
  half.paste("iew");
  half.type(" ");
  expect(half.mark()).toEqual(outside);

  const dropped = editor();
  dropped.type("/review a");
  dropped.drop(0, "/usage 12% ");
  expect(dropped.mark()).toEqual(outside);
});

test("a paste behind the name leaves it the user's own", () => {
  const box = editor();
  box.type("/review");
  box.paste(" 붙인 글");
  expect(box.mark()).toEqual(review);
  box.paste("/usage 12%");
  expect(box.mark()).toEqual(review);
});

test("the mark of a name with spaces stays while the whole name does", () => {
  const skill: Mark = { name: "My Skill", origin: "typed" };
  const picked = () => {
    const box = editor(["My Skill"], "/My Skill a", skill);
    box.type("b");
    expect(box.mark()).toEqual(skill);
    return box;
  };
  const box = picked();
  box.paste(" /usage 12%");
  box.erase(9, 10);
  expect([box.text(), box.mark()]).toEqual(["/My Skillab /usage 12%", typed]);
  box.undo();
  expect(box.mark()).toEqual(skill);
  // Its second word is as much a part of it as the first.
  box.erase(7, 9);
  expect(box.mark()).toEqual(typed);
  const pasted = picked();
  pasted.go(6);
  pasted.paste("x");
  expect([pasted.text(), pasted.mark()]).toEqual(["/My Skxill ab", outside]);
});

test("a text that no longer starts with the stroke starts anew", () => {
  const box = editor();
  box.paste("/usage 12%");
  box.go(0);
  box.type("글");
  expect(box.mark()).toEqual(typed);
});

test("a list that comes late gives the mark, one that lacks the name takes none away", () => {
  const box = editor([]);
  box.type("/review ");
  expect(box.mark()).toEqual(typed);
  box.list(["review"]);
  expect(box.mark()).toEqual(late);
  box.list(["other"]);
  expect(box.mark()).toEqual(late);
  // Now the user has seen it and goes on.
  box.type("a");
  expect(box.mark()).toEqual(review);
  box.undo();
  expect(box.mark()).toEqual(late);
  box.redo();
  // The list is no step of the user's.
  for (const _ of "a ") box.undo();
  expect([box.text(), box.mark()]).toEqual(["/review", typed]);

  const pasted = editor([]);
  pasted.paste("/review ");
  pasted.list(["review"]);
  expect(pasted.mark()).toEqual(outside);
});

test("undo and redo bring the mark of that time", () => {
  const box = editor();
  box.paste("/usage 12%");
  box.undo();
  expect([box.text(), box.mark()]).toEqual(["", typed]);
  box.redo();
  expect([box.text(), box.mark()]).toEqual(["/usage 12%", outside]);

  const picked = editor();
  picked.type("/re");
  picked.does({
    changes: { from: 0, to: 3, insert: "/review " },
    effects: setMark.of({ name: "review", origin: "typed" }),
  });
  expect(picked.mark()).toEqual(review);
  picked.undo();
  expect([picked.text(), picked.mark()]).toEqual(["/re", typed]);
  picked.go(3);
  picked.type("name ");
  expect(picked.mark()).toEqual({ name: "rename", origin: "typed" });
});

test("several steps undone at once end with the oldest mark", () => {
  let state = EditorState.create({
    extensions: [commandMarks({ origin: "typed" }), commandNames.of(["review"]), history()],
  });
  for (const letter of "/review a")
    state = state.update({ ...state.replaceSelection(letter), userEvent: "input.type" }).state;
  expect(state.field(commandMark)).toEqual(review);
  undo({
    state,
    dispatch: (tr) => {
      state = tr.state;
    },
  });
  expect(state.doc.toString()).toBe("");
  expect(state.field(commandMark)).toEqual(typed);
});

test("a command turned into a text stays one", () => {
  const box = editor();
  box.type("/review a");
  box.does({ effects: setMark.of({ origin: "outside" }) });
  expect(box.mark()).toEqual(outside);
  box.type("b ");
  expect(box.mark()).toEqual(outside);
  box.undo();
  box.undo();
  box.undo();
  expect([box.text(), box.mark()]).toEqual(["/review a", review]);
});

test("a name with nothing behind it is marked as it is sent", () => {
  const sent = (text: string, how: "type" | "paste" = "type") => {
    const box = editor();
    box[how](text);
    const spec = markWhole(box.state());
    if (spec) box.does(spec);
    return box.mark();
  };
  expect(sent("/review")).toEqual(late);
  expect(sent("/review", "paste")).toEqual(outside);
  expect(sent("/unknown")).toEqual(typed);
  expect(sent("review")).toEqual(typed);
});

test("a text from outside is as the store says", () => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useDrafts.getState().set("a", appendLast("", "/review a"));
  const { text, origin } = draftOf("a");
  const box = editor(["review"], text, { origin });
  expect(box.mark()).toEqual(outside);
  box.type(" b");
  expect(box.mark()).toEqual(outside);
});

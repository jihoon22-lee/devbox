import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ChatCommand } from "../../../rpc/gen/rpc";
import { setEnterSends } from "../../settings/preferences";
import { appendLast, draftOf, useDrafts } from "../detail/drafts";
import { ChatEditor } from "./ChatEditor";
import { commandSource } from "./commandSource";
import { contentOf } from "./content";
import type { Found, SuggestNow, SuggestSource } from "./suggest";
import { boxText, chatEditor, composeText, pasteText, pressKey, typeText } from "./testing";

// The list of candidates above the line that is written.

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
});
afterEach(() => {
  cleanup();
  setEnterSends(false);
});

const settled = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));
const cursor = () => chatEditor().state.selection.main.head;
const COMMANDS = [
  { name: "review", description: "바뀐 코드를 살펴본다" },
  { name: "rename", description: "이름을 바꾼다" },
  { name: "compact", description: "문맥을 줄인다" },
];
function open(commands: ChatCommand[] | null = COMMANDS, more: SuggestSource[] = []) {
  const onSubmit = vi.fn();
  const told: (SuggestNow | undefined)[] = [];
  const node = (commands: ChatCommand[] | null, sources = [commandSource(commands), ...more]) => (
    <ChatEditor
      key="a"
      task="a"
      placeholder=""
      commands={commands?.map(({ name }) => name) ?? []}
      suggest={sources}
      onSuggest={(now) => told.push(now)}
      onSubmit={onSubmit}
    />
  );
  const view = render(node(commands));
  act(() => chatEditor().focus());
  return {
    onSubmit,
    view,
    told,
    box: () => chatEditor().contentDOM,
    show: (commands: ChatCommand[] | null) => view.rerender(node(commands)),
  };
}
const options = () => screen.queryAllByRole("option").map((option) => option.textContent);
const labels = () =>
  screen.queryAllByRole("option").map((option) => option.querySelector(".cm-completionLabel")?.textContent);
/** The candidate a pick takes, as a screen reader is told of it. */
const chosen = () => {
  const id = chatEditor().contentDOM.getAttribute("aria-activedescendant");
  return id === null ? undefined : document.getElementById(id)?.querySelector(".cm-completionLabel")?.textContent;
};
const marked = () => draftOf("a").command;
/** Past the time in which a list that has just opened takes no pick. */
const later = () => {
  const now = Date.now() + 100;
  vi.spyOn(Date, "now").mockReturnValue(now);
};
const type = async (text: string) => {
  for (const letter of text) typeText(letter);
  await settled();
};

test("typing a stroke opens it, with the first one chosen", async () => {
  const { told, box } = open();
  await type("/");
  expect(screen.getByRole("listbox", { name: "후보" })).toBeInTheDocument();
  expect(options()).toEqual(["/review바뀐 코드를 살펴본다", "/rename이름을 바꾼다", "/compact문맥을 줄인다"]);
  expect(chosen()).toBe("/review");
  await type("re");
  expect(labels()).toEqual(["/review", "/rename"]);
  expect(told.at(-1)).toMatchObject({ source: "command", query: "re", found: { items: [{}, {}] } });
  await type(" ");
  expect(options()).toEqual([]);
  expect(told.at(-1)).toBeUndefined();
  expect(box()).not.toHaveAttribute("aria-activedescendant");
});

test("the arrows choose another one", async () => {
  open();
  // The time stands still.
  const now = Date.now();
  vi.spyOn(Date, "now").mockReturnValue(now);
  await type("/");
  // Too early to move: the cursor must not leave the word instead.
  pressKey({ key: "ArrowUp" });
  expect([chosen(), cursor()]).toEqual(["/review", 1]);
  later();
  pressKey({ key: "ArrowDown" });
  expect(chosen()).toBe("/rename");
  pressKey({ key: "ArrowUp" });
  pressKey({ key: "ArrowUp" });
  expect(chosen()).toBe("/compact");
  expect(cursor()).toBe(1);
});

test.each(["Enter", "Tab"])("a_pick_writes_and_does_not_send: %s", async (key) => {
  setEnterSends(true);
  const { onSubmit, told } = open();
  await type("/re");
  later();
  pressKey({ key });
  expect([boxText(), cursor(), marked()]).toEqual(["/review ", 8, "review"]);
  // Of the user's own doing, unlike the mark of a list that comes later.
  expect(draftOf("a")).toMatchObject({ origin: "typed", late: undefined });
  expect(screen.getByRole("status")).toHaveTextContent("명령으로 보냅니다: /review");
  expect(options()).toEqual([]);
  expect(told.at(-1)).toBeUndefined();
  await settled();
  expect(options()).toEqual([]);
  expect(onSubmit).not.toHaveBeenCalled();
});

test("a_name_typed_in_full_is_the_one_that_is_picked", async () => {
  open([
    { name: "review-all", description: "" },
    { name: "review-pr", description: "" },
    { name: "review", description: "" },
  ]);
  await type("/");
  later();
  // Also after another one was chosen on the way.
  pressKey({ key: "ArrowDown" });
  for (const letter of "revie") await type(letter);
  expect(chosen()).toBe("/review-pr");
  await type("w");
  expect(chosen()).toBe("/review");
  pressKey({ key: "Enter" });
  expect([boxText(), marked()]).toEqual(["/review ", "review"]);
});

test("a_picked_name_with_a_space_goes_out_as_that_command", async () => {
  open([{ name: "My Skill", description: "" }]);
  await type("/my");
  later();
  pressKey({ key: "Enter" });
  await type("a b");
  expect(boxText()).toBe("/My Skill a b");
  expect(screen.getByRole("status")).toHaveTextContent("명령으로 보냅니다: /My Skill");
  expect(contentOf(draftOf("a"))).toEqual({ type: "command", name: "My Skill", args: "a b" });
});

test("a click picks as well, and the box keeps the focus", async () => {
  const { onSubmit, box } = open();
  await type("/");
  const press = createEvent.mouseDown(screen.getAllByRole("option")[1]!);
  fireEvent(screen.getAllByRole("option")[1]!, press);
  expect(press.defaultPrevented).toBe(true);
  expect([boxText(), marked()]).toEqual(["/rename ", "rename"]);
  expect(box()).toHaveFocus();
  expect(onSubmit).not.toHaveBeenCalled();
});

test("a_click_during_a_composition_picks_nothing", async () => {
  const { box } = open();
  await type("/");
  fireEvent.compositionStart(box());
  composeText("이");
  await settled();
  const press = createEvent.mouseDown(screen.getByRole("option"));
  fireEvent(screen.getByRole("option"), press);
  // The box keeps the focus, and with it the syllable.
  expect([press.defaultPrevented, boxText()]).toEqual([true, "/이"]);
  fireEvent.compositionEnd(box());
  fireEvent.mouseDown(screen.getByRole("option"));
  expect([boxText(), marked()]).toEqual(["/rename ", "rename"]);
});

test("a pick takes the whole word and the space that is there", async () => {
  open();
  await type("/view a");
  act(() => chatEditor().dispatch({ selection: { anchor: 1 } }));
  await type("re");
  later();
  pressKey({ key: "Enter" });
  expect([boxText(), cursor(), marked()]).toEqual(["/review a", 8, "review"]);
});

describe.each([true, false])("the_enter_that_ends_a_composition_picks_nothing, Enter sends: %s", (enterSends) => {
  test.each(["A", "B"])("order %s", async (order) => {
    setEnterSends(enterSends);
    const { onSubmit, box } = open();
    await type("/");
    fireEvent.compositionStart(box());
    composeText("ㅇ");
    composeText("이", 1);
    await settled();
    expect(labels()).toEqual(["/rename"]);
    later();
    fireEvent.keyDown(box(), { key: "Process", code: "Enter", keyCode: 229, isComposing: true });
    // The letters go in once more, so the list looks for them anew as the key arrives.
    composeText("이", 1);
    fireEvent.compositionEnd(box());
    if (order === "B") fireEvent.keyDown(box(), { key: "Enter", code: "Enter", keyCode: 13 });
    fireEvent.keyUp(box(), { key: "Enter", code: "Enter", keyCode: 13 });
    expect(boxText()).toBe("/이");
    await settled();
    expect(boxText()).toBe("/이");
    expect(labels()).toEqual(["/rename"]);
    expect(onSubmit).not.toHaveBeenCalled();
    // The next one is a press of its own.
    pressKey({ key: "Enter" });
    expect([boxText(), marked()]).toEqual(["/rename ", "rename"]);
    expect(onSubmit).not.toHaveBeenCalled();
  });
});

test("a_held_enter_neither_sends_nor_breaks_the_line", async () => {
  setEnterSends(true);
  const { onSubmit, box } = open();
  await type("/re");
  later();
  fireEvent.keyDown(box(), { key: "Enter" });
  for (let i = 0; i < 5; i++) fireEvent.keyDown(box(), { key: "Enter", repeat: true });
  fireEvent.keyUp(box(), { key: "Enter" });
  expect(boxText()).toBe("/review ");
  expect(onSubmit).not.toHaveBeenCalled();
  pressKey({ key: "Enter" });
  expect(onSubmit).toHaveBeenCalledTimes(1);
});

test.each([true, false])("an_enter_right_after_the_list_opens_does_nothing, Enter sends: %s", async (enterSends) => {
  setEnterSends(enterSends);
  const { onSubmit } = open();
  const now = Date.now();
  vi.spyOn(Date, "now").mockReturnValue(now);
  await type("/re");
  pressKey({ key: "Enter" });
  expect([boxText(), labels()]).toEqual(["/re", ["/review", "/rename"]]);
  expect(onSubmit).not.toHaveBeenCalled();
});

test("an Enter while the list looks for the next letter does nothing either", async () => {
  setEnterSends(true);
  const { onSubmit } = open();
  await type("/r");
  later();
  typeText("e");
  pressKey({ key: "Enter" });
  pressKey({ key: "ArrowDown" });
  expect([boxText(), cursor()]).toEqual(["/re", 3]);
  expect(onSubmit).not.toHaveBeenCalled();
  await settled();
  pressKey({ key: "Enter" });
  expect(boxText()).toBe("/review ");
});

test("Ctrl+Enter sends what is written, whatever is chosen", async () => {
  const { onSubmit, told } = open();
  await type("/re");
  later();
  pressKey({ key: "Enter", ctrlKey: true });
  expect(onSubmit).toHaveBeenCalledTimes(1);
  expect(boxText()).toBe("/re");
  // Nothing is being looked for any more: the next Enter must not pick.
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
});

test("undo_brings_the_typed_word_back", async () => {
  open();
  await type("/re");
  later();
  pressKey({ key: "Enter" });
  // What is written right behind it is a step of its own.
  typeText("a");
  pressKey({ key: "z", ctrlKey: true });
  expect([boxText(), marked()]).toEqual(["/review ", "review"]);
  pressKey({ key: "z", ctrlKey: true });
  expect([boxText(), marked()]).toEqual(["/re", undefined]);
  await settled();
  expect(options()).toEqual([]);
});

test("undo brings back the mark that was there", async () => {
  open([{ name: "re", description: "" }, ...COMMANDS]);
  typeText("/re a");
  expect(marked()).toBe("re");
  act(() => chatEditor().dispatch({ selection: { anchor: 3 } }));
  await type("v");
  later();
  pressKey({ key: "Enter" });
  expect([boxText(), marked()]).toEqual(["/review a", "review"]);
  pressKey({ key: "z", ctrlKey: true });
  pressKey({ key: "z", ctrlKey: true });
  expect([boxText(), marked()]).toEqual(["/re a", "re"]);
});

test("a_paste_opens_no_list", async () => {
  const { told } = open();
  pasteText("/review");
  await settled();
  expect(options()).toEqual([]);
  // Nor does a paste into a word that is being looked for keep it open.
  act(() => chatEditor().dispatch({ changes: { from: 0, to: 7 } }));
  await type("/re");
  expect(options()).toHaveLength(2);
  pasteText("name");
  await settled();
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
});

test("a pick in a word that was pasted is the user's own doing", async () => {
  open();
  pasteText("/re");
  await type("v");
  expect(draftOf("a").origin).toBe("outside");
  later();
  pressKey({ key: "Enter" });
  expect(draftOf("a")).toMatchObject({ text: "/review ", command: "review", origin: "typed" });
});

test("a text from outside and a moved cursor open none", async () => {
  const { told } = open();
  act(() => useDrafts.getState().set("a", appendLast("", "/review")));
  await settled();
  act(() => chatEditor().dispatch({ selection: { anchor: 3 }, userEvent: "select" }));
  await settled();
  expect(options()).toEqual([]);
  expect(told).toEqual([]);
});

test("Esc closes it until the next letter", async () => {
  const { told } = open();
  await type("/r");
  pressKey({ key: "Escape" });
  await settled();
  expect(options()).toEqual([]);
  // What stands under the box stays: the cursor is where it was.
  expect(told.at(-1)).toMatchObject({ query: "r" });
  await type("e");
  expect(options()).toHaveLength(2);
});

/** Longer than a search that was started for a deletion takes. */
const searched = () => act(() => new Promise<void>((done) => setTimeout(done, 80)));

test.each([
  ["Esc", "v", () => pressKey({ key: "Escape" })],
  ["a moved cursor", "ev", () => act(() => chatEditor().dispatch({ selection: { anchor: 3 }, userEvent: "select" }))],
])("a_deletion_does_not_open_again_what_was_closed_by %s", async (_, letter, close) => {
  open();
  await type("/rev");
  close();
  pressKey({ key: "Backspace" });
  await searched();
  expect(options()).toEqual([]);
  await type(letter);
  expect(labels()).toEqual(["/review"]);
});

test("a_list_that_comes_late_opens_where_the_user_waits", async () => {
  const { told, show } = open(null);
  await type("/re");
  expect(options()).toEqual([]);
  expect(told.at(-1)?.found?.note).toBe("도구가 아직 명령 목록을 알려 주지 않았습니다.");
  show(COMMANDS);
  await waitFor(() => expect(labels()).toEqual(["/review", "/rename"]));
  show([{ name: "reset", description: "" }]);
  await waitFor(() => expect(labels()).toEqual(["/reset"]));
});

test("a_list_that_is_told_anew_keeps_the_choice_and_waits_before_a_pick", async () => {
  const { show } = open();
  await type("/re");
  later();
  pressKey({ key: "ArrowDown" });
  expect(chosen()).toBe("/rename");
  show([{ name: "reset", description: "" }, ...COMMANDS.map((command) => ({ ...command }))]);
  // It counts from the drawing.
  later();
  await waitFor(() => expect(labels()).toEqual(["/reset", "/review", "/rename"]));
  expect(chosen()).toBe("/rename");
  // Nobody has seen this list yet.
  pressKey({ key: "Enter" });
  pressKey({ key: "ArrowUp" });
  expect([boxText(), chosen(), cursor()]).toEqual(["/re", "/rename", 3]);
  later();
  pressKey({ key: "Enter" });
  expect([boxText(), marked()]).toEqual(["/rename ", "rename"]);
});

test("a list that comes late opens nowhere else", async () => {
  const { told, show, box } = open(null);
  await type("/re");
  pressKey({ key: "Enter", ctrlKey: true });
  show(COMMANDS);
  await act(() => new Promise<void>((done) => setTimeout(done, 80)));
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
  show(null);
  await type("n");
  fireEvent.blur(box());
  show(COMMANDS);
  await act(() => new Promise<void>((done) => setTimeout(done, 80)));
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
});

test("deleting_searches_again", async () => {
  const { told } = open();
  await type("/rex");
  expect(options()).toEqual([]);
  expect(told.at(-1)?.found?.note).toBe("맞는 명령이 없습니다.");
  pressKey({ key: "Backspace" });
  await waitFor(() => expect(labels()).toEqual(["/review", "/rename"]));
  expect(told.at(-1)?.found?.note).toBeUndefined();
  pressKey({ key: "Backspace" });
  pressKey({ key: "Backspace" });
  await waitFor(() => expect(labels()).toHaveLength(3));
  pressKey({ key: "Backspace" });
  await settled();
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
});

test("deleting goes on with a list that is shown, and catches up with several at once", async () => {
  open();
  await type("/rview");
  act(() => chatEditor().dispatch({ selection: { anchor: 2 } }));
  await type("e");
  expect(options()).toHaveLength(2);
  pressKey({ key: "Delete" });
  await waitFor(() => expect(labels()).toEqual(["/review", "/rename"]));
  expect(boxText()).toBe("/reiew");
  pressKey({ key: "a", ctrlKey: true });
  await type("/rexyz");
  expect(options()).toEqual([]);
  for (const _ of "xyz") pressKey({ key: "Backspace" });
  await waitFor(() => expect(labels()).toEqual(["/review", "/rename"]));
});

test("the first source that fits is asked, and an answer that takes its time holds up nothing", async () => {
  const asked: string[] = [];
  let answer: (found: Found | undefined) => void = () => {};
  const slow: SuggestSource = {
    id: "path",
    at: ({ before }) => {
      const word = /\/?@(\w*)$/.exec(before);
      return word ? { from: word.index, to: before.length, query: word[1]! } : undefined;
    },
    find(query) {
      asked.push(query);
      return new Promise((resolve) => (answer = resolve));
    },
  };
  const reply = async (...names: string[]) => {
    act(() => answer({ items: names.map((name) => ({ label: name, insert: `@${name} ` })) }));
    await settled();
  };
  const { told, onSubmit } = open(COMMANDS, [slow]);
  await type("/@");
  expect([asked, told.at(-1)?.source]).toEqual([[], "command"]);
  pressKey({ key: "a", ctrlKey: true });
  typeText("a\n");
  await type("@m");
  expect(told.at(-1)).toEqual({ source: "path", query: "m" });
  await type("ai");
  // One question at a time; the last word is asked for once the answer is there.
  expect(asked).toEqual(["m"]);
  await reply("me", "main");
  expect(asked).toEqual(["m", "mai"]);
  expect(options()).toEqual([]);
  expect(told.at(-1)).toEqual({ source: "path", query: "mai" });
  await reply("main");
  expect(options()).toEqual(["main"]);
  later();
  pressKey({ key: "Tab" });
  // A line other than the first, and no command.
  expect([boxText(), cursor(), marked()]).toEqual(["a\n@main ", 8, undefined]);
  // An answer that comes after the place was left is dropped.
  await type("@x");
  await type(" ");
  await reply("xylophone");
  expect([options(), told.at(-1)]).toEqual([[], undefined]);
  expect(onSubmit).not.toHaveBeenCalled();
});

test("an editor that goes away takes what stands under it along", async () => {
  const { told, view } = open();
  await type("/");
  expect(told.at(-1)).toBeDefined();
  view.unmount();
  expect(told.at(-1)).toBeUndefined();
  expect(document.querySelector(".cm-tooltip")).toBeNull();
});

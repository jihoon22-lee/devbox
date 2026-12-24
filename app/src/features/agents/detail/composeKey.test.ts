import { type ComposeAct, composeKey, composeKeys, keysText, type Press, type PressedKey } from "./composeKey";

const enter: PressedKey = { key: "Enter", code: "Enter", keyCode: 13 };
/** The Enter the input method takes while it composes: only `code` tells which key it is. */
const held: PressedKey = { key: "Process", code: "Enter", keyCode: 229, isComposing: true };
const ctrl = { ctrlKey: true };
const rest = { enterSends: false, menuOpen: false };
const act = (event: PressedKey, over: Partial<{ enterSends: boolean; menuOpen: boolean; press: Press }> = {}) =>
  composeKey(event, { ...rest, ...over });

// One case for each line of the table, in its order.
test.each<[string, PressedKey, Parameters<typeof act>[1], ComposeAct]>([
  ["Alt", { ...enter, altKey: true, ...ctrl }, {}, "none"],
  ["Meta", { ...enter, metaKey: true }, { enterSends: true }, "none"],
  ["composing with Ctrl", { ...held, ...ctrl }, {}, "send"],
  ["composing with Ctrl after a newline", { ...held, ...ctrl }, { press: "newline" }, "send"],
  ["composing without Ctrl", held, { enterSends: true, menuOpen: true }, "none"],
  ["composing with Shift", { ...held, shiftKey: true }, {}, "none"],
  ["composing, told by keyCode", { key: "Process", code: "NumpadEnter", keyCode: 229 }, { enterSends: true }, "none"],
  ["after a send", { ...enter, ...ctrl }, { press: "send" }, "none"],
  ["after a pick", { ...enter, shiftKey: true }, { press: "pick" }, "none"],
  ["held from elsewhere", { ...enter, repeat: true }, {}, "none"],
  ["held after a composition", { ...enter, repeat: true }, { press: "composed" }, "none"],
  ["Ctrl+Enter", { ...enter, ...ctrl }, { menuOpen: true }, "send"],
  ["Ctrl+Enter after a composition", { ...enter, ...ctrl }, { press: "composed" }, "none"],
  ["Shift+Enter", { ...enter, shiftKey: true }, { enterSends: true, menuOpen: true }, "newline"],
  ["a held newline", { ...enter, repeat: true }, { press: "newline" }, "newline"],
  ["a held newline where Enter sends", { ...enter, repeat: true }, { press: "newline", enterSends: true }, "none"],
  ["after a composition, menu open", enter, { press: "composed", menuOpen: true }, "none"],
  ["after a composition, off", enter, { press: "composed" }, "newline"],
  ["menu open", enter, { menuOpen: true, enterSends: true }, "pick"],
  ["Enter sends", enter, { enterSends: true }, "send"],
  ["plain Enter", enter, {}, "newline"],
  ["Tab in an open menu", { key: "Tab" }, { menuOpen: true }, "pick"],
  ["Tab without a menu", { key: "Tab" }, {}, "none"],
  ["Shift+Tab", { key: "Tab", shiftKey: true }, { menuOpen: true }, "none"],
  ["a held Tab", { key: "Tab", repeat: true }, { menuOpen: true }, "none"],
  ["Tab after its pick", { key: "Tab" }, { menuOpen: true, press: "pick" }, "none"],
  ["a composing Tab", { key: "Tab", isComposing: true }, { menuOpen: true }, "none"],
  ["Esc in an open menu", { key: "Escape" }, { menuOpen: true }, "close"],
  ["Esc without a menu", { key: "Escape" }, {}, "none"],
  ["a composing Esc", { key: "Process", code: "Escape", keyCode: 229 }, { menuOpen: true }, "none"],
  ["an arrow", { key: "ArrowDown" }, { menuOpen: true, enterSends: true }, "none"],
  ["PageUp", { key: "PageUp" }, { menuOpen: true }, "none"],
])("%s", (_name, event, now, expected) => {
  expect(act(event, now)).toBe(expected);
});

test("no combination does two things at once", () => {
  const broken: string[] = [];
  const both = [false, true];
  for (const key of ["Enter", "Tab", "Escape", "ArrowDown", "a"])
    for (const ctrlKey of both)
      for (const shiftKey of both)
        for (const isComposing of both)
          for (const repeat of both)
            for (const enterSends of both)
              for (const menuOpen of both)
                for (const press of [undefined, "newline", "send", "pick", "composed"] as const) {
                  const event = { key, code: key, ctrlKey, shiftKey, isComposing, repeat };
                  const got = composeKey(event, { enterSends, menuOpen, press });
                  const goes = got === "send" || got === "pick";
                  const wrong =
                    (isComposing && got !== "none" && !(ctrlKey && got === "send")) ||
                    ((repeat || press === "send" || press === "pick" || press === "composed") && goes) ||
                    ((press === "send" || press === "pick") && got === "newline") ||
                    (!enterSends && !ctrlKey && got === "send") ||
                    (!menuOpen && (got === "pick" || got === "close"));
                  if (wrong) broken.push(JSON.stringify({ ...event, enterSends, menuOpen, press, got }));
                }
  expect(broken).toEqual([]);
});

test("the words say which key does what", () => {
  expect(keysText(false, "보내기")).toBe("Enter 줄바꿈, Ctrl+Enter 보내기");
  expect(keysText(true, "보내기")).toBe("Shift+Enter 줄바꿈, Enter 보내기");
});

/** A box as the page drives it: what a key does that nothing prevents is the browser's own. */
function box(now: { enterSends?: boolean; menuOpen?: boolean } = {}) {
  const done = { send: 0, pick: 0, close: 0, newline: 0 };
  const keys = composeKeys({
    enterSends: () => !!now.enterSends,
    menuOpen: () => !!now.menuOpen,
    send: () => void done.send++,
    pick: () => void done.pick++,
    close: () => void done.close++,
  });
  const down = (event: PressedKey) => {
    const answer = keys.down(event);
    const native = (event.key === "Enter" || event.key === "Process") && event.code !== "KeyK";
    if (!answer.prevent && !event.isComposing && native) done.newline++;
    return answer;
  };
  return { keys, down, done };
}
const only = (over: Partial<Record<"send" | "pick" | "newline", number>>) => ({
  send: 0,
  pick: 0,
  close: 0,
  newline: 0,
  ...over,
});
/** What waits for the end of a composition has had its turn. */
const settle = () => vi.runAllTimers();

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

type Box = ReturnType<typeof box>;
const orders = {
  A({ keys, down }: Box, more = {}) {
    keys.compositionStart();
    down({ ...held, ...more });
    keys.compositionEnd();
    keys.up(enter);
  },
  B({ keys, down }: Box, more = {}) {
    keys.compositionStart();
    down({ ...held, ...more });
    keys.compositionEnd();
    down({ ...enter, ...more });
    keys.up(enter);
  },
  C({ keys, down }: Box, more = {}) {
    keys.compositionStart();
    keys.compositionEnd();
    down({ ...enter, ...more });
    keys.up(enter);
  },
};
const modes = { off: {}, on: { enterSends: true }, menu: { menuOpen: true } };

// The twelve cells of the order table.
test.each<[keyof typeof orders | "B with Ctrl", keyof typeof modes, ReturnType<typeof only>]>([
  ["A", "off", only({})],
  ["A", "on", only({})],
  ["A", "menu", only({})],
  ["B", "off", only({ newline: 1 })],
  ["B", "on", only({})],
  ["B", "menu", only({})],
  ["C", "off", only({ newline: 1 })],
  ["C", "on", only({ send: 1 })],
  ["C", "menu", only({ pick: 1 })],
  ["B with Ctrl", "off", only({ send: 1 })],
  ["B with Ctrl", "on", only({ send: 1 })],
  ["B with Ctrl", "menu", only({ send: 1 })],
])("order %s, %s", (order, mode, expected) => {
  const one = box(modes[mode]);
  if (order === "B with Ctrl") orders.B(one, ctrl);
  else orders[order](one);
  settle();
  expect(one.done).toEqual(expected);
});

test("a send pressed during a composition goes once, in the task after it", async () => {
  const one = box();
  one.keys.compositionStart();
  expect(one.down({ ...held, ...ctrl })).toEqual({ act: "send", prevent: true });
  one.keys.submit();
  settle();
  expect(one.done.send).toBe(0);
  one.keys.compositionEnd();
  one.keys.submit();
  // An editor puts the last letter in during a microtask after `compositionend`.
  await Promise.resolve();
  expect(one.done.send).toBe(0);
  settle();
  expect(one.done.send).toBe(1);
});

test("a wait with no open composition does not hold back the next send", () => {
  for (const press of ["key", "button"] as const) {
    const one = box();
    // An Enter the input method takes while no composition is open.
    one.down({ ...held, ...ctrl });
    one.keys.up(enter);
    if (press === "key") one.down({ ...enter, ...ctrl });
    else one.keys.submit();
    expect(one.done.send).toBe(1);
    one.keys.compositionEnd();
    settle();
    expect(one.done.send).toBe(1);
  }
});

test("a composing Enter that begins as a repeat is spent on the composition too", () => {
  const one = box({ enterSends: true });
  one.keys.compositionStart();
  one.down({ ...held, repeat: true });
  one.keys.compositionEnd();
  expect(one.down(enter)).toEqual({ act: "none", prevent: true });
  expect(one.done.send).toBe(0);
});

test("a_held_enter_acts_once", () => {
  for (const [now, did] of [
    [{}, only({ send: 1 })],
    [{ menuOpen: true, enterSends: true }, only({ pick: 1 })],
  ] as const) {
    const one = box(now);
    one.down({ ...enter, ctrlKey: !("menuOpen" in now) });
    for (let i = 0; i < 5; i++) expect(one.down({ ...enter, repeat: true })).toEqual({ act: "none", prevent: true });
    expect(one.done).toEqual(did);
  }
});

test("a_key_held_from_elsewhere_does_nothing", () => {
  const one = box({ enterSends: true });
  expect(one.down({ ...enter, repeat: true })).toEqual({ act: "none", prevent: true });
  expect(one.done).toEqual(only({}));
});

test("another_key_drops_a_waiting_send", () => {
  const one = box();
  one.keys.compositionStart();
  one.down({ ...held, ...ctrl });
  // Letting go of Ctrl or Shift, or holding them, keeps it.
  one.down({ key: "Process", code: "ControlLeft", keyCode: 229, isComposing: true });
  one.down({ key: "Shift", code: "ShiftLeft" });
  one.down({ key: "Process", code: "KeyK", keyCode: 229, isComposing: true });
  one.keys.compositionEnd();
  settle();
  expect(one.done.send).toBe(0);
});

test("a_reset_drops_a_waiting_send", () => {
  for (const ended of [false, true]) {
    const one = box();
    one.keys.compositionStart();
    one.down({ ...held, ...ctrl });
    if (ended) one.keys.compositionEnd();
    one.keys.reset();
    one.keys.compositionEnd();
    settle();
    expect(one.done.send).toBe(0);
  }
});

test("losing_the_focus_frees_the_press", () => {
  const one = box({ enterSends: true });
  one.down(enter);
  one.keys.blur();
  one.down(enter);
  expect(one.done.send).toBe(2);
});

test("a Tab that picked is kept from moving the focus while it is held, and Esc closes", () => {
  const open = { menuOpen: true };
  const one = box(open);
  expect(one.down({ key: "Tab" })).toEqual({ act: "pick", prevent: true });
  open.menuOpen = false;
  expect(one.keys.down({ key: "Tab", repeat: true })).toEqual({ act: "none", prevent: true });
  // The Tab's press is not the Enter's.
  expect(one.keys.down(enter)).toEqual({ act: "newline", prevent: false });
  one.keys.up({ key: "Tab" });
  expect(one.keys.down({ key: "Tab" })).toEqual({ act: "none", prevent: false });
  open.menuOpen = true;
  expect(one.keys.down({ key: "Escape" })).toEqual({ act: "close", prevent: true });
  expect(one.done).toEqual({ ...only({ pick: 1 }), close: 1 });
});

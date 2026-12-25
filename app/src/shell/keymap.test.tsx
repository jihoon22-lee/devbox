import { fireEvent, render } from "@testing-library/react";
import { McpCatalog } from "../features/tools/api/mcp/McpCatalog";
import type { McpState } from "../features/tools/api/mcp/session";
import { PaneCommands } from "../workbench/PaneCommands";
import { allowedWhileFocused, type Binding, matches, popupOpen, useKeymap } from "./keymap";
import { useShellKeys } from "./useShellKeys";

const binding: Binding = {
  id: "palette",
  code: "KeyP",
  ctrl: true,
  shift: true,
  scope: "app",
  label: "명령",
  run: vi.fn(),
};
test("physical keys reject composition, 229 and extra meta", () => {
  expect(
    matches(new KeyboardEvent("keydown", { code: "KeyP", key: "ㅔ", ctrlKey: true, shiftKey: true }), binding),
  ).toBe(true);
  for (const extra of [{ isComposing: true }, { keyCode: 229 }, { metaKey: true }])
    expect(
      matches(new KeyboardEvent("keydown", { code: "KeyP", ctrlKey: true, shiftKey: true, ...extra }), binding),
    ).toBe(false);
});
test("terminal and editor preserve editing chords", () => {
  for (const scope of ["terminal", "editor"] as const) {
    expect(allowedWhileFocused(binding, scope)).toBe(true);
    expect(allowedWhileFocused({ ...binding, code: "Space" }, scope)).toBe(false);
    expect(allowedWhileFocused({ ...binding, shift: false }, scope)).toBe(false);
    expect(allowedWhileFocused({ ...binding, code: "Digit2", shift: false }, scope)).toBe(true);
    expect(allowedWhileFocused({ ...binding, code: "F1", ctrl: false, shift: false }, scope)).toBe(true);
    expect(allowedWhileFocused({ ...binding, code: "ArrowLeft", ctrl: false, shift: false, alt: true }, scope)).toBe(
      false,
    );
  }
});
test("modal editing and navigation stay inside dialog", () => {
  const run = vi.fn();
  function Test() {
    useKeymap([{ ...binding, run }]);
    return (
      <div role="dialog">
        <input aria-label="검색" />
      </div>
    );
  }
  const view = render(<Test />);
  const input = view.getByRole("textbox");
  input.focus();
  fireEvent.keyDown(input, { code: "KeyP", ctrlKey: true, shiftKey: true });
  expect(run).not.toHaveBeenCalled();
});
test("a key that no shortcut has does not look through the page", () => {
  const run = vi.fn();
  function Test() {
    useKeymap([{ ...binding, run }]);
    return <input />;
  }
  const input = render(<Test />).getByRole("textbox");
  const looked = vi.spyOn(document, "querySelector");
  // With long conversations on screen each letter would wait for it.
  for (const code of ["KeyA", "Space", "KeyP"]) fireEvent.keyDown(input, { code });
  expect(looked).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { code: "KeyP", ctrlKey: true, shiftKey: true });
  expect(run).toHaveBeenCalledOnce();
  looked.mockRestore();
});
test("capture owns allowed terminal chords even if the terminal stops propagation", () => {
  const run = vi.fn(),
    terminal = vi.fn();
  function Test() {
    useKeymap([{ ...binding, run }]);
    return (
      <div data-keyscope="terminal">
        <input
          aria-label="터미널"
          onKeyDown={(event) => {
            event.stopPropagation();
            terminal();
          }}
        />
      </div>
    );
  }
  const view = render(<Test />);
  const input = view.getByRole("textbox");
  input.focus();
  fireEvent.keyDown(input, { code: "KeyP", ctrlKey: true, shiftKey: true });
  expect(run).toHaveBeenCalledOnce();
  expect(terminal).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { code: "KeyP", ctrlKey: true });
  expect(run).toHaveBeenCalledOnce();
  expect(terminal).toHaveBeenCalledOnce();
});
const section: Binding = {
  id: "go./agents",
  code: "Digit1",
  ctrl: true,
  scope: "global",
  label: "에이전트",
  run: vi.fn(),
};
function pressSection(children: React.ReactNode) {
  const run = vi.fn();
  function Test() {
    useKeymap([{ ...section, run }]);
    return children;
  }
  const view = render(<Test />);
  fireEvent.keyDown(window, { code: "Digit1", ctrlKey: true });
  view.unmount();
  return run;
}
test("the permanent MCP item list does not stop app shortcuts", () => {
  const state = { tools: [], resources: [], prompts: [], next: {}, results: [] } as unknown as McpState;
  expect(pressSection(<McpCatalog state={state} send={vi.fn()} />)).toHaveBeenCalledOnce();
});
test.each([
  ["open select", <div key="select" role="listbox" data-state="open" />],
  // CodeMirror's completion list carries no data-state.
  ["editor completion", <ul key="completion" role="listbox" />],
  ["menu", <div key="menu" role="menu" />],
  ["dialog", <div key="dialog" role="dialog" />],
  ["alert dialog", <div key="alert" role="alertdialog" />],
])("app shortcuts stay with an open %s", (_, popup) => {
  expect(pressSection(popup)).not.toHaveBeenCalled();
});

test("a popup that is closing does not count as open", () => {
  const add = (html: string) => document.body.insertAdjacentHTML("beforeend", html);
  expect(popupOpen()).toBe(false);
  add('<div data-test role="dialog" data-state="closed"><div role="listbox"></div></div>');
  add('<div data-test role="listbox" data-inline></div>');
  expect(popupOpen()).toBe(false);
  add('<div data-test role="menu" data-state="open"></div>');
  expect(popupOpen()).toBe(true);
  for (const node of document.querySelectorAll("[data-test]")) node.remove();
});

/** The window's own keys and the pane keys, with the focus in a shell or in an editor. */
function Keys({ scope, menu }: { scope: "terminal" | "editor"; menu?: boolean }) {
  const router = { history: { back: vi.fn(), forward: vi.fn() } } as unknown as Parameters<
    typeof useShellKeys
  >[0]["router"];
  useShellKeys({ label: "main", router, forward: undefined, showPalette: vi.fn(), openProjects: vi.fn() });
  return (
    <>
      <PaneCommands kinds={{}} />
      <div data-keyscope={scope}>
        <input aria-label="초점" />
      </div>
      {menu && <div role="menu" />}
    </>
  );
}
const paneKeys: [string, KeyboardEventInit][] = [
  ["Ctrl+Tab", { code: "Tab", ctrlKey: true }],
  ["Ctrl+Shift+Tab", { code: "Tab", ctrlKey: true, shiftKey: true }],
  ["Ctrl+PageUp", { code: "PageUp", ctrlKey: true }],
  ["Ctrl+PageDown", { code: "PageDown", ctrlKey: true }],
  ["Ctrl+Alt+→", { code: "ArrowRight", ctrlKey: true, altKey: true }],
  ["Ctrl+Alt+↑", { code: "ArrowUp", ctrlKey: true, altKey: true }],
  ["Ctrl+F6", { code: "F6", ctrlKey: true }],
  ["Ctrl+Shift+F6", { code: "F6", ctrlKey: true, shiftKey: true }],
];
const programKeys: [string, KeyboardEventInit][] = [
  ["F6", { code: "F6" }],
  ["Shift+F6", { code: "F6", shiftKey: true }],
  ["Alt+←", { code: "ArrowLeft", alt: true, altKey: true } as KeyboardEventInit],
];
function taken(scope: "terminal" | "editor", keys: [string, KeyboardEventInit][], menu = false) {
  const view = render(<Keys scope={scope} menu={menu} />);
  const input = view.getByRole("textbox", { name: "초점" });
  input.focus();
  const names = keys.filter(([, init]) => !fireEvent.keyDown(input, init)).map(([name]) => name);
  view.unmount();
  return names;
}
const all = [...paneKeys, ...programKeys].map(([name]) => name);

test("a shell keeps F6 and Alt+arrows; the other pane keys are taken before it", () => {
  expect(taken("terminal", [...paneKeys, ...programKeys])).toEqual(paneKeys.map(([name]) => name));
});
test("an editor gives F6 up as well", () => {
  expect(taken("editor", [...paneKeys, ...programKeys])).toEqual(all.filter((name) => name !== "Alt+←"));
});
test("an open menu or a composition keeps every pane key", () => {
  expect(taken("terminal", [...paneKeys, ...programKeys], true)).toEqual([]);
  for (const extra of [{ isComposing: true }, { keyCode: 229 }])
    expect(
      taken(
        "editor",
        [...paneKeys, ...programKeys].map(([name, init]) => [name, { ...init, ...extra }]),
      ),
    ).toEqual([]);
});

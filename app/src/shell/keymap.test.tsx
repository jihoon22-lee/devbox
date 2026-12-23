import { fireEvent, render } from "@testing-library/react";
import { McpCatalog } from "../features/tools/api/mcp/McpCatalog";
import type { McpState } from "../features/tools/api/mcp/session";
import { allowedWhileFocused, type Binding, matches, popupOpen, useKeymap } from "./keymap";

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

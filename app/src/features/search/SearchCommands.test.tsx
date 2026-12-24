import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { SearchCommands } from "./SearchCommands";

afterEach(cleanup);
test("Ctrl+Shift+F yields to a focused terminal and ignores IME", () => {
  resetWorkbench();
  const opened = () => activePane(useWorkbench.getState().layout);
  render(
    <>
      <SearchCommands />
      <div data-keyscope="terminal">
        <textarea aria-label="terminal" />
      </div>
      <input aria-label="plain" />
    </>,
  );
  document.querySelector<HTMLTextAreaElement>("textarea")!.focus();
  fireEvent.keyDown(window, { code: "KeyF", ctrlKey: true, shiftKey: true });
  expect(opened()).toBeUndefined();
  document.querySelector<HTMLInputElement>("input")!.focus();
  fireEvent.keyDown(window, { code: "KeyF", ctrlKey: true, shiftKey: true, isComposing: true });
  expect(opened()).toBeUndefined();
  fireEvent.keyDown(window, { code: "KeyF", ctrlKey: true, shiftKey: true });
  expect(opened()).toEqual({ kind: "page", name: "search" });
});

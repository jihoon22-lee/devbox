import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { noteKey, noteTarget } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { showNotes } from "./test-pane";
import { NotesWire } from "./test-wire";
// Keep compilation outside the waits for editor and reader focus.
import "./NoteBody";

vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

let wire: NotesWire;
const path = "a.md";
const drawing = { html: '<span data-at="0"></span>\n<h1>처음</h1>', mermaid: [] };
const button = (name: string) => screen.getByRole("button", { name });
const editor = () => screen.getByRole("textbox", { name: "노트 편집기" });
const reader = () => screen.getByRole("region", { name: "읽기" });

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
  wire = new NotesWire();
  wire.docs.write(noteKey(path), "# 처음\n\n" + "가".repeat(17_000));
  wire.handlers["notes.render"] = () => drawing;
});
afterEach(cleanup);

async function open() {
  showNotes(wire);
  act(() => void openTarget(noteTarget(path)));
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
}

test.each(["click", "Enter"])(
  "a cached reader takes focus without refocusing the outgoing editor (%s)",
  async (how) => {
    const user = userEvent.setup();
    await open();
    await user.click(button("읽기"));
    await waitFor(() => expect(reader()).toHaveFocus());
    await user.click(button("편집"));
    expect(editor()).toHaveFocus();
    if (how === "click") {
      await user.click(button("원문"));
      expect(editor()).toHaveFocus();
    }

    const entered = vi.fn();
    editor().addEventListener("focusin", entered);
    const read = button("읽기");
    if (how === "click") await user.click(read);
    else {
      act(() => read.focus());
      await user.keyboard("{Enter}");
    }
    expect(reader()).toHaveFocus();
    expect(wire.requests("notes.render")).toHaveLength(1);
    expect(entered).not.toHaveBeenCalled();
  },
);

test.each(["failure", "another pane", "composition"])("focus during a slow read respects %s", async (step) => {
  let finish!: () => void;
  wire.handlers["notes.render"] = () =>
    new Promise((resolve, reject) => {
      finish = () => (step === "failure" ? reject(new RpcError("notes.too_large", { limit: 1 })) : resolve(drawing));
    });
  await open();
  await userEvent.click(button("읽기"));
  expect(editor()).toHaveFocus();
  if (step === "another pane") {
    act(() => void openTarget({ kind: "terminal", id: "other" }, { place: "right" }));
    act(() => screen.getByRole("textbox", { name: "셸 입력" }).focus());
  }
  if (step === "composition") fireEvent.compositionStart(editor());
  await act(async () => finish());
  if (step === "composition") {
    expect(editor()).toHaveFocus();
    expect(screen.queryByRole("region", { name: "읽기" })).toBeNull();
    fireEvent.compositionEnd(editor());
  }
  await waitFor(() => expect(reader()).toBeVisible());
  if (step === "failure") expect(button("다시 시도")).toBeEnabled();
  if (step === "another pane") expect(screen.getByRole("textbox", { name: "셸 입력" })).toHaveFocus();
  else expect(reader()).toHaveFocus();
});

test("a button focused before the editor microtask keeps focus through a slow read", async () => {
  let finish!: () => void;
  wire.handlers["notes.render"] = () =>
    new Promise((resolve) => {
      finish = () => resolve(drawing);
    });
  await open();
  const wide = button("넓게 보기");
  fireEvent.click(button("읽기"));
  act(() => wide.focus());
  expect(wide).toHaveFocus();

  await act(async () => Promise.resolve());
  expect(editor()).toBeVisible();
  expect(wide).toHaveFocus();

  await act(async () => finish());
  await waitFor(() => expect(reader()).toBeVisible());
  expect(wide).toHaveFocus();
});

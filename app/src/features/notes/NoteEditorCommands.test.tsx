import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { CommandPalette } from "../../shell/CommandPalette";
import { useCommands } from "../../shell/commands";
import { TooltipProvider, useToasts } from "../../ui";
import { Area } from "../../workbench/Area";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { AgentDataProvider } from "../agents/AgentData";
import { useDocuments } from "../documents/store";
import { NotesCommands } from "./NotesCommands";
import { noteKey, noteTarget } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { NotesWire } from "./test-wire";

const body = vi.hoisted(() => {
  let release = () => {};
  const waiting = new Promise<void>((done) => {
    release = done;
  });
  return { waiting, release };
});
vi.mock(import("./NoteBody"), async (load) => {
  await body.waiting;
  return load();
});

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});
afterEach(cleanup);

function Palette() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        명령 열기
      </button>
      <CommandPalette open={open} onOpenChange={setOpen} />
    </>
  );
}

test("a late note body never takes an earlier palette command or the focus, and accepts a fresh command", async () => {
  resetWorkbench();
  useToasts.setState({ items: [] });
  useNoteViews.setState({ modes: {}, last: "edit", failed: {} });
  const wire = new NotesWire();
  wire.docs.write(noteKey("a.md"), "");
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesCommands navigate={vi.fn()} />
        <Palette />
        <input aria-label="다른 입력" />
        <AgentDataProvider>
          <Area />
        </AgentDataProvider>
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  act(() => void openTarget(noteTarget("a.md")));
  await waitFor(() => expect(useDocuments.getState().find(noteKey("a.md"))?.state).toBe("Clean"));
  expect(screen.getByText("노트 화면을 여는 중…")).toBeInTheDocument();
  const add = screen.getByRole("button", { name: "하위 페이지 추가" });
  const link = screen.getByRole("button", { name: "관련 작업 연결" });
  expect(add).toBeDisabled();
  expect(link).toBeDisabled();
  const run = (id: string) => act(() => useCommands.getState().items.get(id)!.run());
  run("notes.subPage");
  run("notes.related");
  expect(screen.queryByRole("dialog")).toBeNull();
  run("notes.blockMenu");
  run("notes.insertBlock");
  act(() => void openTarget({ kind: "empty", id: "elsewhere" }));
  expect(screen.queryByRole("article", { name: "노트 a" })).toBeNull();
  act(() => void openTarget(noteTarget("a.md")));
  const other = screen.getByRole("textbox", { name: "다른 입력" });
  other.focus();
  body.release();
  const editor = await screen.findByRole("textbox", { name: "노트 편집기" }, { timeout: 10_000 });
  await waitFor(() => expect(editor).toHaveAttribute("aria-readonly", "false"));
  expect(other).toHaveFocus();
  const insert = () => screen.queryByRole("combobox", { name: "넣을 블록 찾기" });
  expect(insert()).toBeNull();
  expect(wire.requests("notes.create")).toEqual([]);
  expect(screen.getByRole("button", { name: "하위 페이지 추가" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "관련 작업 연결" })).toBeEnabled();

  const user = userEvent.setup();
  const choose = async (label: string) => {
    await user.click(screen.getByRole("button", { name: "명령 열기" }));
    fireEvent.change(screen.getByRole("combobox", { name: "명령 검색" }), { target: { value: label } });
    await user.keyboard("{Enter}");
  };
  await choose("노트: 블록 넣기");
  await waitFor(() => expect(insert()).toHaveFocus());
  await user.keyboard("{Escape}");
  await waitFor(() => expect(editor).toHaveFocus());
  await user.keyboard("text");
  await choose("노트: 블록 메뉴");
  await waitFor(() => expect(screen.getByRole("menuitem", { name: "유형 바꾸기" })).toHaveFocus());
  await user.keyboard("{Escape}");
  await waitFor(() => expect(editor).toHaveFocus());
  for (const name of ["하위 페이지 추가", "관련 작업 연결"]) {
    await choose(name);
    expect(await screen.findByRole("dialog", { name })).toBeVisible();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  }
});

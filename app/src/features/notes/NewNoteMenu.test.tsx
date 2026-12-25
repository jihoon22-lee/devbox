import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { resetWorkbench } from "../../workbench/store";
import { NewNoteMenu } from "./NewNoteMenu";
import { NotesWire } from "./test-wire";
import { listShown, useNoteList } from "./useNoteList";

let wire: NotesWire;
let hide: () => void;
const asked = vi.fn();
const database = vi.fn();
beforeEach(() => {
  resetWorkbench();
  useNoteList.setState(useNoteList.getInitialState());
  asked.mockReset();
  wire = new NotesWire();
  wire.handlers["notes.create"] = () => ({ path: "새 노트.md" });
  hide = listShown();
  render(
    <RpcProvider client={wire.client}>
      <NewNoteMenu onDatabase={database} onTemplate={asked} />
    </RpcProvider>,
  );
});
afterEach(() => {
  cleanup();
  hide();
});

const open = async () => userEvent.click(screen.getByRole("button", { name: "새 노트 메뉴" }));
const items = () => screen.getAllByRole("menuitem").map((item) => item.textContent);

test("with no folder chosen it offers the top and the template dialog", async () => {
  await open();
  expect(items()).toEqual(["보관함 맨 위에 새 노트", "새 데이터베이스…", "템플릿으로 만들기…"]);
  await userEvent.click(screen.getByRole("menuitem", { name: "템플릿으로 만들기…" }));
  await waitFor(() => expect(asked).toHaveBeenCalledWith(""));
});

test("with a chosen folder it can still make the note at the top", async () => {
  useNoteList.setState({ folder: "운영" });
  await open();
  expect(items()).toEqual(["보관함 맨 위에 새 노트", '"운영"에 새 노트', "새 데이터베이스…", "템플릿으로 만들기…"]);
  await userEvent.click(screen.getByRole("menuitem", { name: "보관함 맨 위에 새 노트" }));
  await open();
  await userEvent.click(screen.getByRole("menuitem", { name: '"운영"에 새 노트' }));
  await waitFor(() => expect(wire.requests("notes.create").map((params) => params.folder)).toEqual(["", "운영"]));
});

test("database creation starts in the chosen folder", async () => {
  useNoteList.setState({ folder: "운영" });
  await open();
  await userEvent.click(screen.getByRole("menuitem", { name: "새 데이터베이스…" }));
  await waitFor(() => expect(database).toHaveBeenCalledWith("운영"));
});

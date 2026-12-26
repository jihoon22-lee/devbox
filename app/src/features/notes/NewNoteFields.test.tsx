import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NewNoteFields } from "./NewNoteFields";
import { NotesWire } from "./test-wire";

afterEach(cleanup);

test("with noTemplate [없음] comes first, also with no template, and a gone folder stays chosen", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.templates"] = () => ({ items: [{ name: "daily", path: "templates/daily.md" }] });
  const change = vi.fn();
  const value = { title: "로그", folder: "사라진", template: null };
  render(
    <RpcProvider client={wire.client}>
      <NewNoteFields value={value} onChange={change} noTemplate />
    </RpcProvider>,
  );
  await screen.findByRole("radio", { name: "daily" });
  expect(screen.getAllByRole("radio")[0]).toBe(screen.getByRole("radio", { name: "없음" }));
  expect(screen.getByRole("radio", { name: "없음" })).toBeChecked();
  expect(screen.getByRole("combobox", { name: "폴더" })).toHaveValue("사라진");
  await userEvent.click(screen.getByRole("radio", { name: "daily" }));
  expect(change).toHaveBeenLastCalledWith({ ...value, template: "daily" });
});

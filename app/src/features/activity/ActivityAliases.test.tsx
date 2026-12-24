import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import type { ActivityProject } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { PaneContext } from "../../workbench/pane";
import { NotesWire } from "../notes/test-wire";
import { ActivityAliases } from "./ActivityAliases";

afterEach(cleanup);
const save = "projects.set_activity_aliases";
const list = "projects.activity_profiles";
const submit = () => screen.getByRole("button", { name: "별칭 저장" });
const field = () => screen.getByRole("textbox", { name: "창 제목 별칭" });
function mount() {
  const wire = new NotesWire();
  const rows: ActivityProject[] = [
    { id: "a", path: "/north/api", aliases: ["North"] },
    { id: "b", path: "/south/api", aliases: [] },
  ];
  let revision = 1;
  const refresh = () => {
    const rev = String(++revision);
    act(() => wire.emit("projects.changed", { rev }, rev));
  };
  wire.handlers[list] = () => ({ items: rows, rev: String(revision) });
  wire.handlers[save] = (params) => {
    const p = rows.find((row) => row.id === params.id)!;
    if (JSON.stringify(params.expected) !== JSON.stringify(p.aliases))
      throw new RpcError("projects.activity_aliases_changed");
    p.aliases = params.aliases as string[];
    return { rev: String(++revision) };
  };
  render(
    <RpcProvider client={wire.client}>
      <ActivityAliases />
    </RpcProvider>,
  );
  return { wire, rows, refresh };
}

test("returning to activity settings picks up projects added while the tab was closed", async () => {
  const wire = new NotesWire();
  const page = (open: boolean) => <RpcProvider client={wire.client}>{open && <ActivityAliases />}</RpcProvider>;
  wire.handlers[list] = () => ({ rev: "1", items: [] });
  const { rerender } = render(page(true));
  await screen.findByText(/프로젝트를 등록하면/);
  rerender(page(false));
  wire.handlers[list] = () => ({ rev: "2", items: [{ id: "new", path: "/dev/app", aliases: ["신규 등록"] }] });
  rerender(page(true));
  expect(await screen.findByDisplayValue("신규 등록")).toBeVisible();
});

test("same folder names have distinct paths, drafts and saved aliases", async () => {
  const { wire, rows } = mount();
  const project = await screen.findByRole("combobox", { name: "별칭을 설정할 프로젝트" });
  expect(await screen.findByRole("option", { name: "/north/api" })).toBeInTheDocument();
  expect(field()).toHaveValue("North");
  fireEvent.change(field(), { target: { value: "주문 처리\n North API " } });
  fireEvent.change(project, { target: { value: "b" } });
  expect(field()).toHaveValue("");
  fireEvent.change(field(), { target: { value: "남쪽" } });
  fireEvent.click(submit());
  await screen.findByText("별칭을 저장했습니다.");
  expect(wire.requests(save)).toEqual([{ id: "b", expected: [], aliases: ["남쪽"] }]);
  expect(rows[0]!.aliases).toEqual(["North"]);
  fireEvent.change(project, { target: { value: "a" } });
  expect(field()).toHaveValue("주문 처리\n North API ");
  fireEvent.click(submit());
  await waitFor(() =>
    expect(wire.requests(save)[1]).toEqual({ id: "a", expected: ["North"], aliases: ["주문 처리", "North API"] }),
  );
  await waitFor(() => expect(field()).toHaveValue("주문 처리\nNorth API"));
  fireEvent.change(field(), { target: { value: "" } });
  fireEvent.click(submit());
  await waitFor(() =>
    expect(wire.requests(save)[2]).toEqual({ id: "a", expected: ["주문 처리", "North API"], aliases: [] }),
  );
  expect(wire.requests("activity.set_rules")).toHaveLength(0);
});
test("invalid or disconnected input never mutates activity aliases", async () => {
  const { wire } = mount();
  await screen.findByDisplayValue("North");
  for (const value of ["dev\nDEV", "hi/there", "x\\x", "?", "긴".repeat(65), "a\nb\nc\nd\ne\nf\ng\nh\ni"]) {
    fireEvent.change(field(), { target: { value } });
    expect(submit()).toBeDisabled();
    expect(screen.getByRole("alert")).toBeVisible();
  }
  fireEvent.change(field(), { target: { value: "ok" } });
  expect(submit()).toBeEnabled();
  act(() => wire.close());
  expect(submit()).toBeDisabled();
  expect(wire.requests(save)).toHaveLength(0);
});
test("a concurrent edit or removal does not discard a draft or redirect a save", async () => {
  const { wire, rows, refresh } = mount();
  await screen.findByDisplayValue("North");
  fireEvent.change(field(), { target: { value: "내 입력" } });
  rows[0]!.aliases = ["현재 별칭"];
  refresh();
  await screen.findByText(/저장된 별칭이 바뀌었습니다/);
  expect(screen.getByText(/현재 별칭/)).toBeVisible();
  expect(field()).toHaveValue("내 입력");
  expect(submit()).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "저장된 별칭 불러오기" }));
  expect(field()).toHaveValue("현재 별칭");
  fireEvent.change(field(), { target: { value: "다른 입력" } });
  rows.shift();
  refresh();
  await screen.findByText(/프로젝트 등록이 해제되었습니다/);
  expect(wire.requests(save)).toHaveLength(0);
  expect(screen.queryByDisplayValue("다른 입력")).not.toBeInTheDocument();
});
test("a stale write refetches the current value and leaves the draft editable", async () => {
  const { wire, rows } = mount();
  await screen.findByDisplayValue("North");
  fireEvent.change(field(), { target: { value: "내 입력" } });
  rows[0]!.aliases = ["다른 창"];
  let counter = 3;
  wire.handlers[list] = () => ({ items: rows, rev: String(counter++) });
  fireEvent.click(submit());
  await screen.findByText(/저장된 별칭이 바뀌었습니다/);
  expect(wire.requests(save)).toHaveLength(1);
  expect(field()).toHaveValue("내 입력");
  expect(submit()).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "내 입력으로 계속 편집" }));
  fireEvent.click(submit());
  await waitFor(() => expect(wire.requests(save)[1]).toEqual({ id: "a", expected: ["다른 창"], aliases: ["내 입력"] }));
});

test("an unsuccessful project read offers a retry without losing the alias editor", async () => {
  const { wire } = mount();
  await screen.findByDisplayValue("North");
  fireEvent.change(field(), { target: { value: "보관할 입력" } });
  wire.handlers[list] = () => {
    throw new RpcError("internal");
  };
  act(() => wire.emit("projects.changed", { rev: "3" }, "3"));
  const retry = await screen.findByRole("button", { name: "다시 시도" });
  expect(submit()).toBeDisabled();
  expect(field()).toHaveValue("보관할 입력");
  wire.handlers[list] = () => ({ rev: "4", items: [{ id: "a", path: "/north/api", aliases: ["North"] }] });
  fireEvent.click(retry);
  await waitFor(() => expect(submit()).toBeEnabled());
  expect(field()).toHaveValue("보관할 입력");
});

/** The screen in a pane that can leave the body and come back, as a tab that is hidden does. */
function pane(client: NotesWire["client"], id: number, screen: ReactNode) {
  const info = { id, key: `page:${id}`, active: true, holdsFocus: () => true };
  return (shown: boolean) => (
    <RpcProvider client={client}>
      {shown && <PaneContext.Provider value={info}>{screen}</PaneContext.Provider>}
    </RpcProvider>
  );
}

test("an alias saved while its tab was hidden shows as saved, without the changed warning", async () => {
  const wire = new NotesWire();
  const row = { id: "a", path: "/north/api", aliases: ["North"] };
  let revision = 1;
  wire.handlers[list] = () => ({ rev: String(revision), items: [row] });
  let answer!: () => void;
  wire.handlers[save] = (params) =>
    new Promise((resolve) => {
      answer = () => {
        row.aliases = params.aliases as string[];
        resolve({ rev: String(++revision) });
      };
    });
  const page = pane(wire.client, 9002, <ActivityAliases />);
  const view = render(page(true));
  await screen.findByDisplayValue("North");
  fireEvent.change(field(), { target: { value: "남쪽" } });
  view.rerender(page(false));
  view.rerender(page(true));
  expect(await screen.findByDisplayValue("남쪽")).toBeVisible();
  fireEvent.click(submit());
  await waitFor(() => expect(wire.requests(save)).toHaveLength(1));
  view.rerender(page(false));
  view.rerender(page(true));
  await act(async () => answer());
  await waitFor(() => expect(submit()).toBeDisabled());
  await waitFor(() => expect(field()).toHaveValue("남쪽"));
  expect(screen.queryByText(/저장된 별칭이 바뀌었습니다/)).toBeNull();
  // Nothing is left of the draft: another window's change is shown as it is.
  row.aliases = ["다른 창"];
  revision += 1;
  view.rerender(page(false));
  view.rerender(page(true));
  expect(await screen.findByDisplayValue("다른 창")).toBeVisible();
  expect(screen.queryByText(/저장된 별칭이 바뀌었습니다/)).toBeNull();
});

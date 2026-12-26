import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost } from "../../ui";
import { watchInput } from "../../workbench/input";
import * as open from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { CreateFromTemplate } from "./CreateFromTemplate";
import { noteTarget, titleProblem } from "./notePaths";
import { NotesWire } from "./test-wire";

let wire: NotesWire;
const closed = vi.fn();
beforeEach(() => {
  resetWorkbench();
  closed.mockReset();
  wire = new NotesWire();
  wire.tree = [
    { path: "운영", dir: true, title: "" },
    { path: "운영/점검", dir: true, title: "" },
    { path: "a.md", dir: false, title: "A" },
  ];
  wire.handlers["notes.templates"] = () => ({
    items: [
      { name: "daily", path: "templates/daily.md" },
      { name: "회의록", path: "templates/회의록.md" },
    ],
  });
  wire.handlers["notes.create"] = () => ({ path: "운영/제목 2.md" });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function show() {
  render(
    <RpcProvider client={wire.client}>
      <CreateFromTemplate folder="운영" onClose={closed} />
      <ToastHost />
    </RpcProvider>,
  );
  const dialog = within(await screen.findByRole("dialog", { name: "템플릿으로 노트 만들기" }));
  return {
    dialog,
    title: () => dialog.getByRole("textbox", { name: "제목" }),
    create: () => dialog.getByRole("button", { name: "만들기" }),
  };
}

test("the chosen folder and the first template are preset, and [만들기] sends one request", async () => {
  const opened = vi.spyOn(open, "openTarget");
  const { dialog, title, create } = await show();
  expect(create()).toBeDisabled();
  await dialog.findByRole("radio", { name: "daily" });
  await dialog.findByRole("option", { name: "운영/점검" });
  expect(dialog.getByRole("combobox", { name: "폴더" })).toHaveValue("운영");
  expect(dialog.getAllByRole("option").map((o) => o.textContent)).toEqual(["보관함", "운영", "운영/점검"]);
  expect(dialog.getByRole("radio", { name: "daily" })).toBeChecked();
  await userEvent.selectOptions(dialog.getByRole("combobox", { name: "폴더" }), "운영/점검");
  await userEvent.click(dialog.getByRole("radio", { name: "회의록" }));
  await userEvent.type(title(), "제목");
  fireEvent.submit(title().closest("form")!);
  fireEvent.submit(title().closest("form")!);
  await waitFor(() => expect(closed).toHaveBeenCalledTimes(1));
  expect(wire.requests("notes.create")).toEqual([{ folder: "운영/점검", title: "제목", template: "회의록" }]);
  expect(opened).toHaveBeenCalledWith(noteTarget("운영/제목 2.md"), {});
});

test("a note made after the user went elsewhere opens behind", async () => {
  let answer = (_value: unknown) => {};
  wire.handlers["notes.create"] = () =>
    new Promise((done) => {
      answer = done;
    });
  const stop = watchInput(window);
  const { dialog, title, create } = await show();
  await dialog.findByRole("radio", { name: "daily" });
  await userEvent.type(title(), "제목");
  await userEvent.click(create());
  expect(create()).toBeDisabled();
  // The user writes somewhere else while the answer is awaited.
  const elsewhere = document.body.appendChild(document.createElement("textarea"));
  fireEvent.keyDown(elsewhere, { key: "a" });
  elsewhere.remove();
  const opened = vi.spyOn(open, "openTarget");
  await act(async () => answer({ path: "운영/제목.md" }));
  await waitFor(() => expect(opened).toHaveBeenCalledWith(noteTarget("운영/제목.md"), { show: "behind" }));
  stop();
});

test("a failure that arrives after the dialog was left is still told", async () => {
  let fail = (_error: unknown) => {};
  wire.handlers["notes.create"] = () =>
    new Promise((_done, refuse) => {
      fail = refuse;
    });
  const view = render(
    <RpcProvider client={wire.client}>
      <CreateFromTemplate folder="" onClose={closed} />
      <ToastHost />
    </RpcProvider>,
  );
  await screen.findByRole("radio", { name: "daily" });
  await userEvent.type(screen.getByRole("textbox", { name: "제목" }), "제목");
  await userEvent.click(screen.getByRole("button", { name: "만들기" }));
  view.rerender(
    <RpcProvider client={wire.client}>
      <CreateFromTemplate folder={null} onClose={closed} />
      <ToastHost />
    </RpcProvider>,
  );
  await act(async () => fail(new RpcError("notes.busy")));
  expect(await screen.findByText("노트 링크를 고치는 중입니다.")).toBeVisible();
  expect(closed).not.toHaveBeenCalled();
});

const pending = () => {
  const request = { answer: (_value: unknown) => {}, refuse: (_error: unknown) => {} };
  wire.handlers["notes.create"] = () =>
    new Promise((done, refuse) => {
      request.answer = done;
      request.refuse = refuse;
    });
  return request;
};

test("the fields are locked while the request runs, and a refusal gives the title back its focus", async () => {
  const request = pending();
  const { dialog, title, create } = await show();
  await dialog.findByRole("radio", { name: "daily" });
  await userEvent.type(title(), "제목");
  await userEvent.click(create());
  expect(title()).toBeDisabled();
  expect(dialog.getByRole("combobox", { name: "폴더" })).toBeDisabled();
  expect(dialog.getByRole("radio", { name: "회의록" })).toBeDisabled();
  expect(dialog.getByRole("button", { name: "취소" })).toBeEnabled();
  await act(async () => request.refuse(new RpcError("notes.busy")));
  await waitFor(() => expect(title()).toHaveFocus());
  expect(title()).toBeEnabled();
  // The failure was about the former input.
  expect(dialog.getByRole("alert")).toHaveTextContent("노트 링크를 고치는 중입니다.");
  await userEvent.type(title(), "2");
  expect(dialog.queryByRole("alert")).toBeNull();
});

test("a note of a cancelled dialog opens behind, and a later dialog is left alone", async () => {
  const request = pending();
  const opened = vi.spyOn(open, "openTarget");
  const dialogFor = (folder: string | null) => (
    <RpcProvider client={wire.client}>
      <CreateFromTemplate folder={folder} onClose={closed} />
    </RpcProvider>
  );
  const view = render(dialogFor("운영"));
  await screen.findByRole("radio", { name: "daily" });
  await userEvent.type(screen.getByRole("textbox", { name: "제목" }), "제목");
  await userEvent.click(screen.getByRole("button", { name: "만들기" }));
  view.rerender(dialogFor(null));
  view.rerender(dialogFor(""));
  await screen.findByRole("radio", { name: "daily" });
  await act(async () => request.answer({ path: "운영/제목.md" }));
  await waitFor(() => expect(opened).toHaveBeenCalledWith(noteTarget("운영/제목.md"), { show: "behind" }));
  expect(closed).not.toHaveBeenCalled();
  expect(screen.getByRole("textbox", { name: "제목" })).toHaveValue("");
  expect(screen.getByRole("textbox", { name: "제목" })).toBeEnabled();
});

test("without a template it says so and makes nothing", async () => {
  wire.handlers["notes.templates"] = () => ({ items: [] });
  const { dialog, title, create } = await show();
  await dialog.findByText("등록된 템플릿이 없습니다.");
  await userEvent.type(title(), "제목");
  expect(create()).toBeDisabled();
});

test("a title the daemon would refuse keeps [만들기] off and says why under the field", async () => {
  const { dialog, title, create } = await show();
  await dialog.findByRole("radio", { name: "daily" });
  expect(title()).toHaveAccessibleDescription("제목을 입력해 주세요.");
  fireEvent.change(title(), { target: { value: "가".repeat(86) } });
  expect(title()).toHaveAccessibleDescription("제목이 너무 깁니다. 더 짧게 입력해 주세요.");
  expect(create()).toBeDisabled();
  fireEvent.change(title(), { target: { value: "회의" } });
  expect(create()).toBeEnabled();
  expect(dialog.getByRole("textbox", { name: "제목" })).not.toHaveAttribute("aria-invalid");
});

test("titleProblem: empty, over 256 bytes and control characters", () => {
  expect(titleProblem("  ")).toBe("제목을 입력해 주세요.");
  expect(titleProblem("a".repeat(256))).toBeUndefined();
  expect(titleProblem("a".repeat(257))).toBe("제목이 너무 깁니다. 더 짧게 입력해 주세요.");
  expect(titleProblem("가".repeat(85))).toBeUndefined();
  expect(titleProblem("a\u0007b")).toBe("제목에 쓸 수 없는 제어 글자가 있습니다.");
  expect(titleProblem(" 회의\t")).toBeUndefined();
});

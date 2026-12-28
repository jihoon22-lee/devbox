import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { PaneContext } from "../../../workbench/pane";
import { ProjectWire } from "../../projects/test-wire";
import { task } from "../test-fixtures";
import { TitleEditor } from "./TitleEditor";

function opening() {
  const wire = new ProjectWire();
  const item = { ...task("a", "running", 1000), title: "처음 제목" };
  render(
    <RpcProvider client={wire.client}>
      <TitleEditor task={item} />
    </RpcProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "제목 고치기" }));
  return { wire, item, input: screen.getByRole("textbox", { name: "작업 제목" }) };
}
async function open() {
  const view = opening();
  await waitFor(() => expect(view.wire.client.state).toBe("ready"));
  return view;
}
const sent = (wire: ProjectWire) => wire.requests("agents.set_title").map((request) => request.params);

test("a save pressed before the first welcome cannot run against the newly attached daemon", async () => {
  const { wire, input, item } = opening();
  expect(wire.client.state).toBe("connecting");
  fireEvent.change(input, { target: { value: "연결 전 제목" } });
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("요청이 취소되었습니다.");
  expect(wire.client.state).toBe("ready");
  expect(sent(wire)).toEqual([]);
  expect(input).toHaveValue("연결 전 제목");
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toEqual([{ id: "a", title: "연결 전 제목", expect: { title: item.title } }]));
  await act(async () => wire.reply("agents.set_title", { ...item, title: "연결 전 제목" }));
  await waitFor(() => expect(screen.queryByRole("textbox")).toBeNull());
});

test("Enter saves, but not the Enter that ends a composition", async () => {
  const { wire, item, input } = await open();
  fireEvent.change(input, { target: { value: "새 제목" } });
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  await act(async () => {});
  expect(sent(wire)).toEqual([]);
  fireEvent.compositionEnd(input);
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  expect(sent(wire)[0]).toEqual({ id: "a", title: "새 제목", expect: { title: "처음 제목" } });
  await act(async () => wire.reply("agents.set_title", { ...item, title: "새 제목" }));
  await waitFor(() => expect(screen.queryByRole("textbox")).not.toBeInTheDocument());
});

test("after title_changed the input stays and the next save expects the current title", async () => {
  const { wire, input } = await open();
  fireEvent.change(input, { target: { value: "내가 쓴 제목" } });
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.set_title", -1).id,
      error: { code: "agents.title_changed", detail: { title: "그사이 제목" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "그사이 제목이 바뀌었습니다: 그사이 제목 그래도 고치려면 다시 저장하세요.",
  );
  expect(input).toHaveValue("내가 쓴 제목");
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(2));
  expect(sent(wire)[1]).toEqual({ id: "a", title: "내가 쓴 제목", expect: { title: "그사이 제목" } });
});

test.each(["Escape", "취소"])("%s puts the title back without saving", async (how) => {
  const { wire, input } = await open();
  fireEvent.change(input, { target: { value: "버릴 제목" } });
  if (how === "Escape") fireEvent.keyDown(input, { key: "Escape" });
  else fireEvent.click(screen.getByRole("button", { name: how }));
  expect(screen.getByRole("heading", { name: "처음 제목" })).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "제목 고치기" }));
  expect(screen.getByRole("textbox", { name: "작업 제목" })).toHaveValue("처음 제목");
  expect(sent(wire)).toEqual([]);
});

test("while the save is pending neither Escape nor [취소] closes, so the typed text is not lost", async () => {
  const { wire, input } = await open();
  fireEvent.change(input, { target: { value: "보내는 중인 제목" } });
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  await waitFor(() => expect(screen.getByRole("button", { name: "취소" })).toBeDisabled());
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.getByRole("textbox", { name: "작업 제목" })).toHaveValue("보내는 중인 제목");
});

test.each(["Escape", "취소", "저장"])("after closing by %s the focus is back on [제목 고치기]", async (how) => {
  const { wire, item, input } = await open();
  expect(input).toHaveFocus();
  if (how === "Escape") fireEvent.keyDown(input, { key: "Escape" });
  else {
    screen.getByRole("button", { name: how }).focus();
    fireEvent.click(screen.getByRole("button", { name: how }));
  }
  if (how === "저장") {
    await waitFor(() => expect(sent(wire)).toHaveLength(1));
    await act(async () => wire.reply("agents.set_title", item));
  }
  await waitFor(() => expect(screen.getByRole("button", { name: "제목 고치기" })).toHaveFocus());
});

test("a refused save is one sentence with its diagnostic ID once", async () => {
  const { wire } = await open();
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.set_title", -1).id,
      error: { code: "agents.title_invalid" },
      diagnosticId: "d-1",
    }),
  );
  expect((await screen.findByRole("alert")).textContent).toBe(
    "에이전트 작업 제목을 확인해 주세요. 120자 이내의 제목을 입력해 주세요. · 진단 d-1",
  );
});

test("a half-typed title stays through a hidden tab, takes no focus back, and a save answered then closes it", async () => {
  const wire = new ProjectWire();
  const item = { ...task("a", "running", 1000), title: "처음 제목" };
  const info = { id: 9101, key: "agent:a", active: true, holdsFocus: () => true };
  const page = (shown: boolean) => (
    <RpcProvider client={wire.client}>
      {shown && (
        <PaneContext.Provider value={info}>
          <TitleEditor task={item} />
        </PaneContext.Provider>
      )}
    </RpcProvider>
  );
  const view = render(page(true));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  fireEvent.click(screen.getByRole("button", { name: "제목 고치기" }));
  const input = () => screen.getByRole("textbox", { name: "작업 제목" });
  expect(input()).toHaveFocus();
  fireEvent.change(input(), { target: { value: "쓰던 제목" } });
  view.rerender(page(false));
  view.rerender(page(true));
  expect(input()).toHaveValue("쓰던 제목");
  expect(input()).not.toHaveFocus();
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(1));
  view.rerender(page(false));
  view.rerender(page(true));
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await act(async () => {});
  expect(sent(wire)).toHaveLength(1);
  // Refused while hidden: the title the user has not seen is not expected by the next save.
  view.rerender(page(false));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.set_title", -1).id,
      error: { code: "agents.title_changed", detail: { title: "그사이 제목" } },
    }),
  );
  view.rerender(page(true));
  fireEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(sent(wire)).toHaveLength(2));
  expect(sent(wire)[1]).toMatchObject({ expect: { title: "처음 제목" } });
  await act(async () => wire.reply("agents.set_title", { ...item, title: "쓰던 제목" }));
  await waitFor(() => expect(screen.queryByRole("textbox")).not.toBeInTheDocument());
});

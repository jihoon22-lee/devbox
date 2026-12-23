import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "./ProjectData";
import { ProjectSwitcher } from "./ProjectSwitcher";
import { ProjectTitle } from "./ProjectTitle";
import { useCurrentProject } from "./store";
import { ProjectWire, projects } from "./test-wire";

function Harness() {
  const [open, setOpen] = useState(false);
  return (
    <ProjectDataProvider>
      <ProjectTitle onOpen={() => setOpen(true)} />
      <ProjectSwitcher open={open} onOpenChange={setOpen} />
    </ProjectDataProvider>
  );
}
function Standalone() {
  const [open, setOpen] = useState(true);
  return <ProjectSwitcher open={open} onOpenChange={setOpen} />;
}
async function setup(standalone = false) {
  const wire = new ProjectWire();
  render(<RpcProvider client={wire.client}>{standalone ? <Standalone /> : <Harness />}</RpcProvider>);
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  return wire;
}
const selectedRow = () => screen.getAllByRole("row").find((row) => row.getAttribute("aria-selected") === "true");
async function list(wire: ProjectWire) {
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
}
beforeEach(() => {
  useCurrentProject.getState().set(undefined);
});
test("shared title/switcher have one subscription; keyboard selection, IME, reset and focus restoration", async () => {
  const wire = await setup();
  await list(wire);
  const trigger = screen.getByRole("button", { name: "프로젝트 전환" });
  await userEvent.click(trigger);
  const input = screen.getByRole("combobox");
  await userEvent.type(input, "family");
  expect(screen.getAllByRole("row")).toHaveLength(3);
  expect(document.getElementById(input.getAttribute("aria-activedescendant")!)).toHaveTextContent("family");
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(useCurrentProject.getState().id).toBeUndefined();
  expect(fireEvent.keyDown(input, { key: "ArrowDown" })).toBe(false);
  await userEvent.keyboard("{Enter}");
  expect(useCurrentProject.getState().id).toBe("b");
  await waitFor(() => expect(trigger).toHaveFocus());
  expect(trigger).toHaveTextContent("family");
  await userEvent.click(trigger);
  expect(screen.getByRole("combobox")).toHaveValue("");
  expect(screen.getAllByRole("row")).toHaveLength(4);
  expect(wire.sent.filter((m) => m.type === "subscribe")).toHaveLength(1);
  const sub = wire.sent.find((m) => m.type === "subscribe")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
});
test("removal defaults to cancel, retains selection until authoritative success and restores nested focus", async () => {
  const wire = await setup(true);
  await list(wire);
  act(() => useCurrentProject.getState().set("a"));
  const remove = await screen.findByRole("button", { name: "devbox 제거" });
  await userEvent.click(remove);
  expect(screen.getByRole("button", { name: "취소" })).toHaveFocus();
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(wire.requests("projects.remove")).toHaveLength(0);
  await waitFor(() => expect(screen.getByRole("combobox")).toHaveFocus());
  await userEvent.keyboard("{ArrowDown}{Alt>}{ArrowRight}{/Alt}{Enter}");
  expect(screen.getByRole("dialog", { name: "프로젝트 제거" })).toHaveTextContent("family");
  await userEvent.keyboard("{Escape}");
  await userEvent.click(remove);
  await userEvent.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  await waitFor(() => expect(wire.requests("projects.remove")).toHaveLength(1));
  expect(wire.request("projects.remove").params).toEqual({ id: "a" });
  expect(useCurrentProject.getState().id).toBe("a");
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: "프로젝트" })).toBeInTheDocument();
  expect(screen.getByRole("status")).toHaveTextContent("제거 중");
  expect(screen.getByRole("button", { name: "프로젝트 추가" })).toBeDisabled();
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "ArrowDown" });
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Enter" });
  expect(useCurrentProject.getState().id).toBe("a");
  await act(async () => wire.reply("projects.remove", { rev: "2" }));
  await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
});
test("list loading/error/retry does not erase persisted selection; empty filtering clamps active option", async () => {
  const wire = await setup(true);
  act(() => useCurrentProject.getState().set("b"));
  expect(screen.getByRole("status")).toHaveTextContent("불러오는 중");
  await act(async () => wire.fail("projects.list"));
  await userEvent.click(await screen.findByRole("button", { name: "다시 시도" }));
  expect(useCurrentProject.getState().id).toBe("b");
  await list(wire);
  const input = screen.getByRole("combobox");
  await userEvent.type(input, "absent");
  expect(input).not.toHaveAttribute("aria-activedescendant");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(useCurrentProject.getState().id).toBe("b");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(selectedRow()).toHaveTextContent("전체");
  await userEvent.clear(input);
  expect(within(screen.getByRole("grid")).getAllByRole("row")[0]).toHaveAttribute("aria-selected", "true");
});

test("nested add cancellation restores focus and successful add survives a later list error", async () => {
  const wire = await setup(true);
  await list(wire);
  const trigger = screen.getByRole("button", { name: "프로젝트 추가" });
  await userEvent.click(trigger);
  await waitFor(() => expect(wire.requests("projects.scan")).toHaveLength(1));
  await act(async () => wire.reply("projects.scan", { candidates: [] }));
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(trigger).toHaveFocus());
  await userEvent.click(trigger);
  await userEvent.type(screen.getByRole("textbox", { name: "폴더 경로" }), "/fixture/added");
  await userEvent.click(screen.getByRole("button", { name: "추가" }));
  await waitFor(() => expect(wire.requests("projects.add")).toHaveLength(1));
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: "프로젝트 추가" })).toBeInTheDocument();
  await act(async () => wire.reply("projects.add", { ...projects[0], id: "new" }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await act(async () => wire.fail("projects.list"));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "프로젝트 추가" })).not.toBeInTheDocument());
  expect(useCurrentProject.getState().id).toBe("new");
  expect(await screen.findByRole("button", { name: "다시 시도" })).toBeInTheDocument();
});

test("grid keyboard reaches the remove action without selecting the project", async () => {
  const wire = await setup(true);
  await list(wire);
  const input = screen.getByRole("combobox");
  await screen.findByRole("button", { name: "devbox 제거" });
  expect(input).toHaveAttribute("aria-haspopup", "grid");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  fireEvent.keyDown(input, { key: "ArrowRight", altKey: true });
  expect(document.getElementById(input.getAttribute("aria-activedescendant")!)).toHaveAttribute(
    "aria-label",
    "family 제거",
  );
  fireEvent.keyDown(input, { key: "Enter" });
  expect(screen.getByRole("dialog", { name: "프로젝트 제거" })).toHaveTextContent("family");
  expect(useCurrentProject.getState().id).toBeUndefined();
  await userEvent.keyboard("{Escape}");
  expect(wire.requests("projects.remove")).toHaveLength(0);
  await waitFor(() => expect(input).toHaveFocus());
});

test("removed projects cannot be selected during a delayed refresh or after failure and reopen", async () => {
  const wire = await setup();
  await list(wire);
  const trigger = screen.getByRole("button", { name: "프로젝트 전환" });
  await userEvent.click(trigger);
  act(() => useCurrentProject.getState().set("a"));
  await userEvent.click(await screen.findByRole("button", { name: "devbox 제거" }));
  await userEvent.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  await waitFor(() => expect(wire.requests("projects.remove")).toHaveLength(1));
  await act(async () => wire.reply("projects.remove", { rev: "4" }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  expect(screen.queryByRole("button", { name: "devbox 제거" })).not.toBeInTheDocument();
  await userEvent.type(screen.getByRole("combobox"), "devbox");
  await userEvent.keyboard("{Enter}");
  expect(useCurrentProject.getState().id).toBeUndefined();
  await act(async () => wire.fail("projects.list"));
  await screen.findByRole("alert");
  await userEvent.keyboard("{Escape}");
  await userEvent.click(trigger);
  expect(screen.queryByRole("button", { name: "devbox 제거" })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests()).toHaveLength(3));
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Enter" });
  expect(useCurrentProject.getState().id).toBe("b");
  // A newer authoritative list still brings unrelated changes through.
  await act(async () => wire.reply("projects.list", { rev: "5", items: [{ ...projects[1], name: "updated" }] }));
  await waitFor(() => expect(trigger).toHaveTextContent("updated"));
});

test("project query diagnostics are visible and copyable with retry available", async () => {
  const user = userEvent.setup();
  const wire = await setup(true);
  const copy = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request().id,
      error: { code: "internal" },
      diagnosticId: "owned-project-diagnostic",
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("owned-project-diagnostic");
  await user.click(screen.getByRole("button", { name: "진단 복사" }));
  expect(copy).toHaveBeenCalledWith("devbox 진단 ID: owned-project-diagnostic");
  expect(screen.getByRole("button", { name: "다시 시도" })).toBeInTheDocument();
});

test.each([false, true])("lost removal response retries only until confirmation is cancelled (%s)", async (cancel) => {
  const wire = await setup(true);
  await list(wire);
  await userEvent.click(await screen.findByRole("button", { name: "devbox 제거" }));
  await userEvent.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  await waitFor(() => expect(wire.requests("projects.remove")).toHaveLength(1));
  const first = wire.request("projects.remove");
  await act(async () => wire.close());
  await screen.findByRole("alert");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("projects.remove")).toHaveLength(1);
  await userEvent.click(screen.getByRole("button", { name: "devbox 제거" }));
  if (cancel) {
    await userEvent.click(screen.getByRole("button", { name: "취소" }));
    await userEvent.click(screen.getByRole("button", { name: "devbox 제거" }));
  }
  await userEvent.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  await waitFor(() => expect(wire.requests("projects.remove")).toHaveLength(2));
  const retryId = wire.request("projects.remove", 1).clientRequestId;
  if (cancel) expect(retryId).not.toBe(first.clientRequestId);
  else expect(retryId).toBe(first.clientRequestId);
});

test("left and right edit the search text while Alt plus arrow selects a result action", async () => {
  const wire = await setup(true);
  await list(wire);
  const input = screen.getByRole("combobox");
  await waitFor(() => expect(input).toHaveAttribute("aria-activedescendant"));
  const cell = input.getAttribute("aria-activedescendant");
  expect(fireEvent.keyDown(input, { key: "ArrowRight", shiftKey: true })).toBe(true);
  expect(fireEvent.keyDown(input, { key: "ArrowLeft", ctrlKey: true })).toBe(true);
  expect(input).toHaveAttribute("aria-activedescendant", cell);
  expect(fireEvent.keyDown(input, { key: "ArrowRight", altKey: true })).toBe(false);
  await waitFor(() => expect(input).not.toHaveAttribute("aria-activedescendant", cell));
});

test.each(["loading", "failed", "empty"])(
  "everything and unlinked stay selectable while the list is %s",
  async (state) => {
    const wire = await setup();
    if (state === "failed") await act(async () => wire.fail("projects.list"));
    if (state === "empty") await act(async () => wire.reply("projects.list", { rev: "1", items: [] }));
    const trigger = screen.getByRole("button", { name: "프로젝트 전환" });
    expect(trigger).toHaveTextContent("전체");
    await userEvent.click(trigger);
    expect(screen.getAllByRole("row")).toHaveLength(2);
    expect(selectedRow()).toHaveTextContent("전체현재");
    await userEvent.keyboard("{ArrowDown}{Enter}");
    expect(useCurrentProject.getState().unlinked).toBe(true);
    expect(trigger).toHaveTextContent("미연결");
    await userEvent.click(trigger);
    expect(selectedRow()).toHaveTextContent("전체");
    expect(screen.getAllByRole("row")[1]).toHaveTextContent("미연결현재");
    await userEvent.keyboard("{ArrowDown}{ArrowUp}{Enter}");
    expect(useCurrentProject.getState().unlinked).toBe(false);
    await userEvent.click(trigger);
    await userEvent.click(screen.getByRole("button", { name: /^미연결/ }));
    expect(useCurrentProject.getState().unlinked).toBe(true);
    await userEvent.click(trigger);
    await userEvent.click(screen.getByRole("button", { name: /^전체/ }));
    expect(useCurrentProject.getState().unlinked).toBe(false);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  },
);

test("a late list re-chooses the first row until the user moves", async () => {
  const wire = await setup(true);
  expect(selectedRow()).toHaveTextContent("전체");
  await list(wire);
  await screen.findByText("/fixture/family");
  expect(selectedRow()).toHaveTextContent("devbox");
});

test("a late list leaves the row the user moved to", async () => {
  const wire = await setup(true);
  await userEvent.keyboard("{ArrowDown}");
  await list(wire);
  await screen.findByText("/fixture/family");
  expect(selectedRow()).toHaveTextContent("미연결");
});

test("a narrow scope starts on everything and marks its own row as current", async () => {
  useCurrentProject.getState().set("b");
  const wire = await setup(true);
  await list(wire);
  await screen.findByText("/fixture/family");
  expect(selectedRow()).toHaveTextContent("전체");
  expect(selectedRow()).not.toHaveTextContent("현재");
  expect(screen.getAllByRole("row")[3]).toHaveTextContent("family현재");
  expect(screen.getAllByText("현재")).toHaveLength(1);
});

test.each([
  ["fixture/family", "b", false],
  ["전체", undefined, false],
  ["미연결", undefined, true],
])("Enter takes the first row that matches %s", async (query, id, unlinked) => {
  useCurrentProject.getState().set("a");
  const wire = await setup(true);
  await list(wire);
  await screen.findByText("/fixture/family");
  await userEvent.type(screen.getByRole("combobox"), query);
  await userEvent.keyboard("{Enter}");
  expect(useCurrentProject.getState()).toMatchObject({ id, unlinked });
});

test("the title names a chosen project only when the list says so", async () => {
  useCurrentProject.getState().set("a");
  const wire = await setup();
  const trigger = screen.getByRole("button", { name: "프로젝트 전환" });
  expect(trigger).toHaveTextContent("프로젝트 확인 중…");
  await act(async () => wire.fail("projects.list"));
  await waitFor(() => expect(trigger).toHaveTextContent(/^프로젝트$/));
  act(() => useCurrentProject.getState().showUnlinked());
  expect(trigger).toHaveTextContent("미연결");
  act(() => useCurrentProject.getState().set(undefined));
  expect(trigger).toHaveTextContent("전체");
});

test("a name still on its way during a refetch is not shown as a failure", async () => {
  const wire = await setup();
  await list(wire);
  const sub = wire.sent.find((message) => message.type === "subscribe")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  act(() => useCurrentProject.getState().set("new"));
  expect(screen.getByRole("button", { name: "프로젝트 전환" })).toHaveTextContent("프로젝트 확인 중…");
});

test("a resting pointer leaves the initial row, a moving one takes the row", async () => {
  useCurrentProject.getState().set("a");
  const wire = await setup(true);
  await list(wire);
  await screen.findByText("/fixture/family");
  const [, unlinked, , family] = screen.getAllByRole("row");
  // A dialog opening under the pointer sends mouseenter without any movement.
  fireEvent.mouseEnter(unlinked!);
  fireEvent.mouseEnter(family!);
  expect(selectedRow()).toHaveTextContent("전체");
  fireEvent.mouseMove(family!);
  expect(selectedRow()).toBe(family);
  fireEvent.mouseMove(unlinked!);
  expect(selectedRow()).toBe(unlinked);
});

test("Enter right after opening under a resting pointer still takes everything", async () => {
  useCurrentProject.getState().set("a");
  const wire = await setup(true);
  await list(wire);
  await screen.findByText("/fixture/family");
  fireEvent.mouseEnter(screen.getAllByRole("row")[3]!);
  await userEvent.keyboard("{Enter}");
  expect(useCurrentProject.getState()).toMatchObject({ id: undefined, unlinked: false });
});

test("a known project name stays in the title after a failed refetch", async () => {
  useCurrentProject.getState().set("a");
  const wire = await setup();
  await list(wire);
  const trigger = screen.getByRole("button", { name: "프로젝트 전환" });
  await waitFor(() => expect(trigger).toHaveTextContent("devbox"));
  const sub = wire.sent.find((message) => message.type === "subscribe")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests()).toHaveLength(2));
  await act(async () => wire.fail("projects.list"));
  await userEvent.click(trigger);
  await screen.findByRole("button", { name: "다시 시도" });
  expect(trigger).toHaveTextContent("devbox");
});

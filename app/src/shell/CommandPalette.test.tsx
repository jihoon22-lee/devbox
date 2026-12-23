import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode, useState } from "react";
import { useToasts } from "../ui";
import { closePane } from "../workbench/layout";
import { openTarget } from "../workbench/open";
import { changeLayout, resetWorkbench, useWorkbench } from "../workbench/store";
import { CommandPalette } from "./CommandPalette";
import { createCommandGroup, useCommands } from "./commands";

beforeEach(() => useCommands.setState({ items: new Map() }));
test("old registration cleanup cannot delete a replacement", () => {
  const command = { id: "one", label: "명령", run: vi.fn() };
  const off = useCommands.getState().register(command);
  useCommands.getState().register(command);
  off();
  expect(useCommands.getState().list()).toHaveLength(1);
});
test("filters Korean commands, handles empty results, restores focus and resets reopening", async () => {
  const run = vi.fn();
  useCommands.getState().register({ id: "switch", label: "프로젝트 전환", run });
  useCommands.getState().register({ id: "settings", label: "설정 열기", run: vi.fn() });
  function Test() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button onClick={() => setOpen(true)}>열기</button>
        <CommandPalette open={open} onOpenChange={setOpen} />
      </>
    );
  }
  render(<Test />);
  const user = userEvent.setup();
  await user.click(screen.getByText("열기"));
  const input = screen.getByRole("combobox");
  await user.type(input, "없음");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  await user.keyboard("{Enter}");
  expect(run).not.toHaveBeenCalled();
  await user.clear(input);
  await user.type(input, "전환");
  expect(screen.getAllByRole("option")).toHaveLength(1);
  expect(document.getElementById(input.getAttribute("aria-activedescendant") ?? "")).toHaveTextContent("프로젝트 전환");
  await user.keyboard("{Enter}");
  expect(run).toHaveBeenCalledOnce();
  await waitFor(() => expect(screen.getByText("열기")).toHaveFocus());
  await user.click(screen.getByText("열기"));
  expect(screen.getByRole("combobox")).toHaveValue("");
});
test("selection clamps on registry removal and arrows prevent default", () => {
  const first = vi.fn(),
    second = vi.fn();
  useCommands.getState().register({ id: "one", label: "하나", run: first });
  const off = useCommands.getState().register({ id: "two", label: "둘", run: second });
  render(<CommandPalette open onOpenChange={() => {}} />);
  const input = screen.getByRole("combobox");
  expect(fireEvent.keyDown(input, { key: "ArrowDown" })).toBe(false);
  act(off);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(first).toHaveBeenCalledOnce();
  expect(second).not.toHaveBeenCalled();
});

test.each(["refresh", "switch", "remove"])(
  "a launch target stays selected across task insertion only while it is still present (%s)",
  (update) => {
    const tasks = createCommandGroup();
    const anchor = { id: "agents.new", label: "새 작업", run: vi.fn() };
    const task = { id: "agents.open.1", label: "작업 1 · 실행 중", fallbackGroup: "agents.open", run: vi.fn() };
    tasks.replace([anchor]);
    const launch = { id: "projects.launch", targetId: "a", label: "시작 구성 실행 · devbox", run: vi.fn() };
    const api = { id: "tools.api.run", label: "API 컬렉션 실행", run: vi.fn() };
    const remove = useCommands.getState().register(launch);
    useCommands.getState().register(api);
    const close = vi.fn();
    render(<CommandPalette open onOpenChange={close} />);
    const input = screen.getByRole("combobox");
    fireEvent.change(input, { target: { value: "실행" } });
    const selected = () => screen.queryByRole("option", { selected: true });
    expect(selected()).toHaveTextContent(launch.label);
    act(() => tasks.replace([anchor, task]));
    expect(selected()).toBe(screen.getAllByRole("option")[1]);
    const run = vi.fn();
    act(() => {
      if (update === "remove") remove();
      else useCommands.getState().register({ ...launch, targetId: update === "switch" ? "b" : "a", run });
    });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(api.run).not.toHaveBeenCalled();
    expect(task.run).not.toHaveBeenCalled();
    expect(launch.run).not.toHaveBeenCalled();
    expect(run).toHaveBeenCalledTimes(update === "refresh" ? 1 : 0);
    expect(close).toHaveBeenCalledTimes(update === "refresh" ? 1 : 0);
    if (update !== "refresh") {
      expect(selected()).toBeNull();
      expect(input).not.toHaveAttribute("aria-activedescendant");
    }
  },
);

test("a removed command cannot transfer its selection to a launch at the same position", () => {
  const remove = useCommands.getState().register({ id: "one", label: "하나", run: vi.fn() });
  const run = vi.fn();
  useCommands.getState().register({ id: "projects.launch", targetId: "a", label: "시작 구성 실행", run });
  render(<CommandPalette open onOpenChange={() => {}} />);
  act(remove);
  const input = screen.getByRole("combobox");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(run).not.toHaveBeenCalled();
  expect(input).not.toHaveAttribute("aria-activedescendant");
});

test("a changed target invalidates a press even when label and callback are shared", async () => {
  const user = userEvent.setup();
  const launch = { id: "projects.launch", targetId: "a", label: "시작 구성 실행 · devbox", run: vi.fn() };
  useCommands.getState().register(launch);
  render(<CommandPalette open onOpenChange={() => {}} />);
  const option = screen.getByRole("option");
  await user.pointer({ target: option, keys: "[MouseLeft>]" });
  act(() => {
    useCommands.getState().register({ ...launch, targetId: "b" });
  });
  fireEvent.mouseMove(option, { buttons: 1 });
  await user.pointer({ target: option, keys: "[/MouseLeft]" });
  expect(launch.run).not.toHaveBeenCalled();
  fireEvent.keyDown(option, { key: "Enter" });
  expect(launch.run).not.toHaveBeenCalled();
  await user.click(option);
  expect(launch.run).toHaveBeenCalledOnce();
});

test("running a command that moves focus keeps focus on the command target instead of restoring trigger", async () => {
  const user = userEvent.setup();
  function Example() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button type="button" onClick={() => setOpen(true)}>
          열기
        </button>
        <input aria-label="대상 입력" />
        <CommandPalette open={open} onOpenChange={setOpen} />
      </>
    );
  }
  useCommands.getState().register({
    id: "focus.target",
    label: "대상으로 이동",
    run: () => (document.querySelector('[aria-label="대상 입력"]') as HTMLInputElement | null)?.focus(),
  });
  render(<Example />);
  await user.click(screen.getByRole("button", { name: "열기" }));
  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.getByRole("textbox", { name: "대상 입력" })).toHaveFocus());
});

test("returns keyboard focus to main if the command removes its trigger", async () => {
  const user = userEvent.setup();
  let hideTrigger = () => {};
  function Example() {
    const [open, setOpen] = useState(false);
    const [visible, setVisible] = useState(true);
    hideTrigger = () => setVisible(false);
    return (
      <main tabIndex={-1}>
        {visible && <button onClick={() => setOpen(true)}>열기</button>}
        <CommandPalette open={open} onOpenChange={setOpen} />
      </main>
    );
  }
  useCommands.getState().register({ id: "hide", label: "닫기", run: () => hideTrigger() });
  render(<Example />);
  await user.click(screen.getByRole("button", { name: "열기" }));
  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.getByRole("main")).toHaveFocus());
});

test.each(["api", "empty", "switch", "arrows"])(
  "releasing over a different row after a task arrives keeps keyboard input on the combobox (%s)",
  async (variant) => {
    const user = userEvent.setup();
    const api = vi.fn(),
      first = vi.fn(),
      second = vi.fn(),
      task = vi.fn(),
      close = vi.fn();
    const tasks = createCommandGroup();
    const anchor = { id: "agents.new", label: "새 작업", run: vi.fn() };
    tasks.replace([anchor]);
    useCommands.getState().register({ id: "tools.api.run", label: "API 컬렉션 실행", run: api });
    useCommands
      .getState()
      .register({ id: "projects.launch", targetId: "a", label: "시작 구성 실행 · 첫 프로젝트", run: first });
    render(
      <StrictMode>
        <CommandPalette open onOpenChange={close} />
      </StrictMode>,
    );
    const input = screen.getByRole("combobox");
    await user.type(input, "실행");
    const options = () => screen.getAllByRole("option");
    const active = () => document.getElementById(input.getAttribute("aria-activedescendant") ?? "");
    const pressed = options()[1]!;
    await user.pointer([{ target: pressed }, { keys: "[MouseLeft>]", target: pressed }]);
    expect(active()).toBe(pressed);
    const focusedOnPress = document.activeElement;
    act(() =>
      tasks.replace([
        anchor,
        { id: "agents.open.1", label: "작업 1 · 실행 중", fallbackGroup: "agents.open", run: task },
      ]),
    );
    const released = options()[1]!;
    await user.pointer([{ target: released }, { keys: "[/MouseLeft]", target: released }]);
    expect(released).toHaveTextContent("API 컬렉션 실행");
    expect(active()).toBe(released);
    expect(close).not.toHaveBeenCalled();
    if (variant === "empty") {
      await user.hover(options()[0]!);
      act(() => tasks.replace([anchor]));
      expect(active()).toBeNull();
    } else if (variant === "switch") {
      act(() => {
        useCommands
          .getState()
          .register({ id: "projects.launch", targetId: "b", label: "시작 구성 실행 · 둘째 프로젝트", run: second });
      });
    } else if (variant === "arrows") {
      await user.keyboard("{ArrowUp}");
      expect(active()).toHaveTextContent("작업 1");
    }
    expect(active()).toBe(screen.queryByRole("option", { selected: true }));
    await user.keyboard("{Enter}");
    expect(first).not.toHaveBeenCalled();
    expect(second).not.toHaveBeenCalled();
    expect(api).toHaveBeenCalledTimes(variant === "api" || variant === "switch" ? 1 : 0);
    expect(task).toHaveBeenCalledTimes(variant === "arrows" ? 1 : 0);
    expect(close).toHaveBeenCalledTimes(variant === "empty" ? 0 : 1);
    expect(focusedOnPress).toBe(input);
    expect(input).toHaveFocus();
  },
);

test("an option can only accept Enter for the active selection outside IME composition", () => {
  const first = vi.fn(),
    second = vi.fn(),
    close = vi.fn();
  useCommands.getState().register({ id: "one", label: "하나", run: first });
  useCommands.getState().register({ id: "two", label: "둘", run: second });
  render(<CommandPalette open onOpenChange={close} />);
  const active = screen.getByRole("option", { selected: true });
  fireEvent.keyDown(screen.getByRole("option", { selected: false }), { key: "Enter" });
  fireEvent.keyDown(active, { key: "Enter", isComposing: true });
  fireEvent.keyDown(active, { key: "Enter", keyCode: 229 });
  expect(second).not.toHaveBeenCalled();
  expect(first).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(active, { key: "Enter" });
  expect(first).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledExactlyOnceWith(false);
});

test.each(["첫 프로젝트", "둘째 프로젝트"])(
  "a command replaced during a pointer press needs a fresh click (%s)",
  async (label) => {
    const user = userEvent.setup();
    const first = vi.fn(),
      second = vi.fn(),
      close = vi.fn();
    useCommands.getState().register({ id: "projects.launch", label: "시작 구성 실행 · 첫 프로젝트", run: first });
    render(<CommandPalette open onOpenChange={close} />);
    const option = screen.getByRole("option");
    await user.pointer({ keys: "[MouseLeft>]", target: option });
    act(() => {
      useCommands.getState().register({ id: "projects.launch", label: `시작 구성 실행 · ${label}`, run: second });
    });
    expect(option).toHaveTextContent(label);
    await user.pointer({ keys: "[/MouseLeft]", target: option });
    expect(first).not.toHaveBeenCalled();
    expect(second).not.toHaveBeenCalled();
    expect(close).not.toHaveBeenCalled();
    await user.click(option);
    expect(second).toHaveBeenCalledOnce();
    expect(close).toHaveBeenCalledExactlyOnceWith(false);
  },
);

test("a matching registration refreshed during a press can still be clicked", async () => {
  const user = userEvent.setup();
  const command = { id: "one", label: "하나", run: vi.fn() };
  useCommands.getState().register(command);
  const close = vi.fn();
  render(<CommandPalette open onOpenChange={close} />);
  const option = screen.getByRole("option");
  await user.pointer({ keys: "[MouseLeft>]", target: option });
  act(() => {
    useCommands.getState().register(command);
  });
  await user.pointer({ keys: "[/MouseLeft]", target: option });
  expect(command.run).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledExactlyOnceWith(false);
});

test("cancelling a press leaves the input ready, and a new click restores dialog focus", async () => {
  const user = userEvent.setup();
  const run = vi.fn();
  useCommands.getState().register({ id: "one", label: "하나", run });
  function Example() {
    const [open, setOpen] = useState(false);
    return (
      <>
        <button type="button" onClick={() => setOpen(true)}>
          열기
        </button>
        <CommandPalette open={open} onOpenChange={setOpen} />
      </>
    );
  }
  render(<Example />);
  const trigger = screen.getByRole("button", { name: "열기" });
  await user.click(trigger);
  const input = screen.getByRole("combobox");
  const option = screen.getByRole("option");
  await user.pointer({ keys: "[MouseRight]", target: option });
  expect(input).toHaveFocus();
  fireEvent.pointerDown(option, { pointerId: 2, button: 0 });
  fireEvent.pointerCancel(option, { pointerId: 2 });
  fireEvent.click(option, { detail: 1 });
  expect(run).not.toHaveBeenCalled();
  expect(input).toHaveFocus();
  await user.click(option);
  expect(run).toHaveBeenCalledOnce();
  await waitFor(() => expect(trigger).toHaveFocus());
});

test("a pane command does not run once the active pane changed; other commands do", () => {
  resetWorkbench();
  localStorage.clear();
  for (const item of useToasts.getState().items) useToasts.getState().dismiss(item.id);
  openTarget({ kind: "run", id: "A" });
  openTarget({ kind: "run", id: "B" });
  const close = vi.fn(),
    settings = vi.fn(),
    onOpenChange = vi.fn();
  useCommands.getState().register({ id: "close", label: "칸 닫기", pane: true, run: close });
  useCommands.getState().register({ id: "settings", label: "설정 열기", run: settings });
  const view = render(<CommandPalette open onOpenChange={onOpenChange} />);
  act(() => void changeLayout((layout) => closePane(layout, "run:B")));
  const panes = useWorkbench.getState().layout.tabs.length;
  fireEvent.click(screen.getByRole("option", { name: "칸 닫기" }));
  expect(close).not.toHaveBeenCalled();
  expect(useWorkbench.getState().layout.tabs).toHaveLength(panes);
  expect(onOpenChange).toHaveBeenCalledWith(false);
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["현재 칸이 바뀌어 실행하지 않았습니다"]);
  fireEvent.click(screen.getByRole("option", { name: "설정 열기" }));
  expect(settings).toHaveBeenCalledOnce();
  view.unmount();

  // Reopened, the pane in front is the one the command is for.
  render(<CommandPalette open onOpenChange={onOpenChange} />);
  fireEvent.click(screen.getByRole("option", { name: "칸 닫기" }));
  expect(close).toHaveBeenCalledOnce();
});
test("a command that becomes a pane command is registered again", () => {
  const group = createCommandGroup();
  const run = vi.fn();
  group.replace([{ id: "one", label: "명령", run }]);
  group.replace([{ id: "one", label: "명령", pane: true, run }]);
  expect(useCommands.getState().items.get("one")?.pane).toBe(true);
  group.clear();
});

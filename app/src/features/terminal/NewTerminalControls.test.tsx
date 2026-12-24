import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useRef } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../../ui";
import { resetWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { NewTerminalControls } from "./NewTerminalControls";
import { handleNewTerminals, useNewTerminal } from "./newTerminal";
import { TerminalCommands } from "./TerminalCommands";
import { ShellScreen } from "./test-shells";

vi.mock("./TerminalView", () => ({
  TerminalView: ({ id, focusRequest, mayFocus }: { id: string; focusRequest?: number; mayFocus?: () => boolean }) => {
    const input = useRef<HTMLTextAreaElement>(null);
    const may = useRef(mayFocus);
    may.current = mayFocus;
    useEffect(() => {
      if (focusRequest !== undefined && (may.current?.() ?? true)) input.current?.focus();
    }, [focusRequest]);
    return <textarea ref={input} aria-label={`view ${id}`} />;
  },
}));

beforeEach(() => {
  useCurrentProject.getState().set(undefined);
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  useNewTerminal.setState({ busy: false });
});

function mount(page = false) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        {page && <TerminalCommands />}
        <NewTerminalControls />
        {page && <ShellScreen />}
      </TooltipProvider>
    </RpcProvider>,
  );
  return wire;
}
function fakeHandler() {
  // A pick never waits for its request: this one stays open.
  const open = vi.fn(() => new Promise<boolean>(() => {}));
  const choose = vi.fn();
  return { open, choose, stop: handleNewTerminals({ open, choose }) };
}
const reply = (wire: ProjectWire, method: string, result: unknown) => act(async () => wire.reply(method, result));
const openMenu = () => userEvent.click(screen.getByRole("button", { name: "새 터미널 메뉴" }));
const pick = async (name: string) => userEvent.click(await screen.findByRole("menuitem", { name }));
async function pickZellij(wire: ProjectWire, name: string) {
  await openMenu();
  await pick("기존 zellij 세션에 붙기");
  await waitFor(() => expect(wire.requests("terminal.zellij_list")).toHaveLength(1));
  await reply(wire, "terminal.zellij_list", { items: [name] });
  await userEvent.click(await screen.findByRole("button", { name }));
}

test("the button and each menu item make their request", async () => {
  const { open, choose, stop } = fakeHandler();
  const wire = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "새 터미널" }));
  expect(open).toHaveBeenLastCalledWith({});
  expect(wire.requests("terminal.profiles")).toHaveLength(0);
  await openMenu();
  await waitFor(() => expect(wire.requests("terminal.profiles")).toHaveLength(1));
  await reply(wire, "terminal.profiles", { items: [{ name: "Python", command: "python3" }] });
  await screen.findByRole("menuitem", { name: "Python" });
  expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual([
    "홈에서 열기",
    "폴더 선택…",
    "Python",
    "기존 zellij 세션에 붙기",
  ]);
  await pick("홈에서 열기");
  expect(open).toHaveBeenLastCalledWith({ at: "home" });
  await openMenu();
  await pick("Python");
  expect(open).toHaveBeenLastCalledWith({ command: "python3", label: "Python" });
  await openMenu();
  await pick("폴더 선택…");
  await waitFor(() => expect(choose).toHaveBeenCalledExactlyOnceWith({}));
  await pickZellij(wire, "existing");
  expect(open).toHaveBeenLastCalledWith({ attachZellij: "existing" });
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(open).toHaveBeenCalledTimes(4);
  stop();
});

test("profiles that cannot be read are asked again from the menu", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await openMenu();
  await waitFor(() => expect(wire.requests("terminal.profiles")).toHaveLength(1));
  await act(async () => wire.fail("terminal.profiles"));
  await screen.findByRole("menuitem", { name: "프로필 다시 불러오기" });
  expect(screen.queryByRole("menuitem", { name: "프로필 불러오는 중…" })).not.toBeInTheDocument();
  await pick("프로필 다시 불러오기");
  await waitFor(() => expect(wire.requests("terminal.profiles")).toHaveLength(2));
  // Still the retry row while it reads again.
  await openMenu();
  expect(await screen.findByRole("menuitem", { name: "프로필 다시 불러오기" })).toBeVisible();
  expect(screen.queryByRole("menuitem", { name: "프로필 불러오는 중…" })).not.toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  await reply(wire, "terminal.profiles", { items: [{ name: "Python", command: "python3" }] });
  await openMenu();
  expect(await screen.findByRole("menuitem", { name: "Python" })).toBeVisible();
  expect(screen.queryByRole("menuitem", { name: "프로필 다시 불러오기" })).not.toBeInTheDocument();
});

test("a disabled row holds the profiles' place while they are read", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await openMenu();
  const names = () => screen.getAllByRole("menuitem").map((item) => item.textContent);
  expect(await screen.findByRole("menuitem", { name: "프로필 불러오는 중…" })).toHaveAttribute("aria-disabled", "true");
  expect(names()).toEqual(["홈에서 열기", "폴더 선택…", "프로필 불러오는 중…", "기존 zellij 세션에 붙기"]);
  await waitFor(() => expect(wire.requests("terminal.profiles")).toHaveLength(1));
  await reply(wire, "terminal.profiles", { items: [{ name: "Python", command: "python3" }] });
  await screen.findByRole("menuitem", { name: "Python" });
  expect(names()).toEqual(["홈에서 열기", "폴더 선택…", "Python", "기존 zellij 세션에 붙기"]);
});

test("nothing can be started while a terminal is being made", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  act(() => useNewTerminal.setState({ busy: true }));
  // Not `disabled`: the browser would take the focus away from a button that has it.
  for (const name of ["새 터미널", "새 터미널 메뉴"]) {
    const button = screen.getByRole("button", { name });
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(button).not.toHaveAttribute("disabled");
  }
  await openMenu();
  await reply(wire, "terminal.profiles", { items: [{ name: "Python", command: "python3" }] });
  for (const name of ["홈에서 열기", "폴더 선택…", "Python", "기존 zellij 세션에 붙기"])
    expect(await screen.findByRole("menuitem", { name })).toHaveAttribute("aria-disabled", "true");
});

const session = {
  id: "z",
  projectId: null,
  title: "z",
  cwd: "/fixture",
  command: "zellij",
  kind: "shell" as const,
  alive: true,
  createdMs: 1,
};
async function created(wire: ProjectWire) {
  const reads = wire.requests("terminal.list").length;
  await reply(wire, "terminal.create", session);
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(reads));
  await reply(wire, "terminal.list", { rev: "2", items: [session] });
  await waitFor(() => expect(screen.getByRole("textbox", { name: "view z" })).toHaveFocus());
}
async function mountedPage() {
  const wire = mount(true);
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await reply(wire, "terminal.list", { rev: "1", items: [] });
  return wire;
}

test("a creation that fails leaves the focus on the button that started it", async () => {
  const wire = await mountedPage();
  const button = screen.getByRole("button", { name: "새 터미널" });
  button.focus();
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(button).toHaveAttribute("aria-disabled", "true");
  expect(button).not.toHaveAttribute("disabled");
  await act(async () => wire.fail("terminal.create"));
  await waitFor(() => expect(button).not.toHaveAttribute("aria-disabled"));
  expect(button).toHaveFocus();
});

test("a zellij pick closes its dialog at once and the focus ends in the new pane", async () => {
  const wire = await mountedPage();
  await pickZellij(wire, "existing");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(wire.request("terminal.create").params).toMatchObject({ command: null, attachZellij: "existing" });
  await created(wire);
});

test("a zellij pick whose folder is gone goes on in the folder dialog and ends in the new pane", async () => {
  const wire = await mountedPage();
  await pickZellij(wire, "existing");
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("terminal.create").id,
      error: { code: "terminal.cwd_invalid", detail: { path: "/gone" } },
    }),
  );
  const dialog = await screen.findByRole("dialog", { name: "폴더 다시 선택" });
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  const folder = within(dialog).getByRole("textbox", { name: "폴더" });
  await userEvent.clear(folder);
  await userEvent.type(folder, "/other");
  await userEvent.click(within(dialog).getByRole("button", { name: "새 터미널 열기" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(2));
  expect(wire.request("terminal.create", 1).params).toMatchObject({ cwd: "/other", attachZellij: "existing" });
  await created(wire);
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

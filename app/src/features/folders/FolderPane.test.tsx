import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { pageSource } from "../../shell/startSource";
import { TooltipProvider } from "../../ui";
import { targetsIn } from "../../workbench/layout";
import { splitPane } from "../../workbench/menus";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { forgetShellPlaces } from "../terminal/shown";
import { TerminalCommands } from "../terminal/TerminalCommands";
import { openShell, ShellScreen } from "../terminal/test-shells";
import { FolderWire, file, page, view } from "./test-wire";

vi.mock("../terminal/TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => <div>view {id}</div>,
}));

// CodeMirror measures text, which jsdom cannot.
beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
beforeEach(() => {
  resetWorkbench();
  forgetShellPlaces();
  localStorage.clear();
});

const shell = (alive = true, more: Record<string, unknown> = {}) => ({
  id: "s1",
  title: "bash",
  alive,
  projectId: null,
  cwd: "/home/u/start",
  currentPath: "/home/u/notes",
  command: "bash",
  kind: "shell",
  createdMs: 1,
  ...more,
});

let rev = 1;
async function listed(wire: FolderWire, items: ReturnType<typeof shell>[]) {
  await act(async () => {
    wire.reply("terminal.list", { rev: String(rev++), items });
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
}
async function mount(items = [shell()]) {
  const wire = new FolderWire();
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <ShellScreen />
        <TerminalCommands />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await listed(wire, items);
  return wire;
}
const openFromList = async () => {
  await userEvent.click(screen.getByRole("button", { name: "bash 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "이 폴더 보기" }));
};
const pane = () => screen.getByRole("region", { name: "bash 폴더" });
const elsewhere = () => act(() => void openTarget({ kind: "empty", id: "away" }));
const back = () => act(() => void openTarget({ kind: "folder", session: "s1" }));
const targets = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root).map(targetKey));

test("[이 폴더 보기] opens the folder of a live shell in a pane named after it", async () => {
  const wire = await mount();
  await openFromList();
  expect(pane()).toBeVisible();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect((await wire.sends("folders.open")).params).toEqual({ session: "s1" });
  await wire.answer("folders.open", view("v1"));
  expect(screen.queryByText("셸이 다른 폴더로 옮겼습니다.")).not.toBeInTheDocument();
  expect(pageSource()).toEqual({ kind: "folder", path: "/home/u/notes" });
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(1), { timeout: 3000 });
  await listed(wire, [shell(true, { currentPath: "/home/u/other" })]);
  expect(await screen.findByText("셸이 다른 폴더로 옮겼습니다.")).toBeVisible();
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("an ended shell has no folder to look into", async () => {
  await mount([shell(false)]);
  await userEvent.click(screen.getByRole("button", { name: "bash 메뉴" }));
  expect(await screen.findByRole("menuitem", { name: "이름 바꾸기" })).toBeInTheDocument();
  expect(screen.queryByRole("menuitem", { name: "이 폴더 보기" })).not.toBeInTheDocument();
});

test.each([
  ["agent", false],
  ["shell", true],
])("registration from the folder of a %s terminal is offered: %s", async (kind, offered) => {
  const wire = await mount([shell(true, { kind })]);
  await openFromList();
  await wire.answer("folders.open", view("v1", "/home/u/elsewhere"));
  await wire.answer("projects.list", { items: [], rev: "1" });
  await wire.answer("agents.list", { items: [], rev: "1" });
  await act(async () => {});
  expect(screen.queryByRole("button", { name: "프로젝트로 등록" }) !== null).toBe(offered);
});

test("the pane keeps its view, file, open folders, tab and reading place while its tab is hidden", async () => {
  const wire = await mount();
  await openFromList();
  // The answer comes while the pane is hidden, and is not asked for again.
  await wire.sends("folders.open");
  await elsewhere();
  await wire.answer("folders.open", view("v1"));
  await back();
  await wire.answer("folders.tree", page(["sub", "directory"], ["a.txt", "file"]));
  await userEvent.click(screen.getByRole("button", { name: "sub" }));
  await wire.answer("folders.tree", page(["in.txt", "file"]), 2);
  await userEvent.click(screen.getByRole("button", { name: "a.txt" }));
  await wire.answer("folders.read", file("kept text"));
  const scroller = () => pane().querySelector<HTMLElement>(".cm-scroller")!;
  expect(await within(pane()).findByRole("textbox", { name: "a.txt" })).toHaveTextContent("kept text");
  Object.defineProperties(scroller(), {
    clientHeight: { configurable: true, get: () => 100 },
    scrollHeight: { configurable: true, get: () => 500 },
  });
  scroller().scrollTop = 250;
  fireEvent.scroll(scroller());
  // jsdom lays nothing out: the next editor is tall from the start.
  const height = vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(500);

  await elsewhere();
  await back();
  expect(wire.requests("folders.open")).toHaveLength(1);
  expect(within(pane()).getByRole("button", { name: "sub" })).toHaveAttribute("aria-expanded", "true");
  expect(within(pane()).getByRole("button", { name: "a.txt" })).toHaveAttribute("aria-current", "true");
  expect(within(pane()).getByRole("textbox")).toHaveTextContent("kept text");
  expect(scroller().scrollTop).toBe(250);
  height.mockRestore();

  await userEvent.click(within(pane()).getByRole("tab", { name: "변경" }));
  await elsewhere();
  await back();
  expect(within(pane()).getByRole("tab", { name: "변경" })).toHaveAttribute("aria-selected", "true");
  expect(wire.requests("folders.open")).toHaveLength(1);
});

test("an ended shell takes its terminal pane along and leaves its folder pane", async () => {
  const wire = await mount();
  await act(() => openShell("s1"));
  await act(() => void openTarget({ kind: "folder", session: "s1" }));
  await wire.answer("folders.open", view("v1"));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(1), { timeout: 3000 });
  await listed(wire, []);
  await waitFor(() => expect(targets()).toEqual(["folder:session:s1"]));
  expect(screen.getByRole("button", { name: "새로고침" })).toBeVisible();
});

test("a folder that cannot be opened says why, and the pane stays until [닫기]", async () => {
  const wire = await mount([]);
  await act(() => void openTarget({ kind: "folder", session: "s1" }));
  await wire.sends("folders.open");
  await wire.refuse("folders.open", "folders.source_not_found");
  expect(await screen.findByText("작업이나 터미널을 찾을 수 없습니다.")).toBeVisible();
  expect(targets()).toEqual(["folder:session:s1"]);
  await userEvent.click(screen.getByRole("button", { name: "다시 열기" }));
  await wire.sends("folders.open", 2);
  await wire.refuse("folders.open", "folders.source_not_found");
  await userEvent.click(await screen.findByRole("button", { name: "닫기" }));
  expect(targets()).toEqual([]);
});

test("a new terminal beside a shell's folder pane starts in that folder", async () => {
  const wire = await mount();
  await act(() => openShell("s1"));
  await openFromList();
  await wire.answer("folders.open", view("v1", "/home/u/notes/deep"));
  await act(() => splitPane("folder:session:s1", "right"));
  await userEvent.click(screen.getByRole("button", { name: /^새 터미널/ }));
  expect((await wire.sends("terminal.create")).params).toMatchObject({ cwd: "/home/u/notes/deep" });
});

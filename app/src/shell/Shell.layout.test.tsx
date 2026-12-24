import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire, projects } from "../features/projects/test-wire";
import { readWorkspace, writeWorkspace } from "../features/projects/workspace";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { useToasts } from "../ui/Toast";
import { openPane } from "../workbench/layout";
import { rowOpener } from "../workbench/menus";
import { openTarget } from "../workbench/open";
import { changeLayout, resetWorkbench, useWorkbench } from "../workbench/store";
import { mounts } from "../workbench/test-kinds";
import { moveSections } from "../workbench/test-moved";
import { useCommands } from "./commands";
import { useLayout } from "./layout";
import { PAGES } from "./pages";
import { Shell } from "./Shell";

beforeEach(() => {
  localStorage.clear();
  useLayout.setState({ listWidth: 260, listCollapsed: false, listAutoCollapsed: false, bottomOpen: false });
});
// jsdom has no ResizeObserver, so the frame follows the window size.
function viewport(width: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 800 });
}
function resize(width: number) {
  act(() => {
    viewport(width);
    window.dispatchEvent(new Event("resize"));
  });
}
async function agents(width: number, address = "/agents") {
  viewport(width);
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  window.history.replaceState({}, "", address);
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
}
const list = () => screen.queryByRole("complementary", { name: "목록" });
const expand = () => screen.queryByRole("button", { name: "목록 펼치기" });
const saved = () => JSON.parse(localStorage.getItem("devbox.layout") ?? "{}").state;
const toggleKey = () => fireEvent.keyDown(window, { code: "KeyB", ctrlKey: true, shiftKey: true });

test("Shell registers layout commands and owns mouse history with one shared toast host", async () => {
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  window.history.replaceState({}, "", "/agents");
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests()).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  const items = useCommands.getState().list();
  expect(items.find((t) => t.id === "layout.list")).toMatchObject({
    label: "목록 접기·펴기",
    keys: ["Ctrl", "Shift", "B"],
  });
  expect(items.find((t) => t.id === "layout.bottom")?.keys).toEqual(["Ctrl", "`"]);
  await userEvent.click(screen.getByRole("button", { name: "터미널" }));
  await waitFor(() => expect(window.location.pathname).toBe("/terminal"));
  await userEvent.click(screen.getByRole("button", { name: "노트" }));
  await waitFor(() => expect(window.location.pathname).toBe("/notes"));
  fireEvent.mouseUp(window, { button: 3 });
  await waitFor(() => expect(window.location.pathname).toBe("/terminal"));
  fireEvent.mouseUp(window, { button: 4 });
  await waitFor(() => expect(window.location.pathname).toBe("/notes"));
  let id = 0;
  act(() => {
    id = useToasts.getState().push({ tone: "info", title: "공통 알림" });
  });
  expect(screen.getAllByRole("region", { name: "알림" })).toHaveLength(1);
  expect(screen.getByText("공통 알림")).toBeInTheDocument();
  act(() => useToasts.getState().dismiss(id));
  view.unmount();
  expect(
    useCommands
      .getState()
      .list()
      .some((t) => t.id === "layout.list"),
  ).toBe(false);
});

test("목록이 접히면 '목록 펼치기' 단추가 보이고, 누르면 목록이 열린다", async () => {
  await agents(1280);
  const aside = list();
  expect(aside).toBeInTheDocument();
  expect(expand()).toBeNull();
  act(() => useLayout.setState({ listCollapsed: true }));
  expect(list()).toBeNull();
  const button = expand()!;
  expect(button).toHaveAttribute("aria-expanded", "false");
  expect(button).toHaveAttribute("aria-controls", aside!.id);
  act(() => button.focus());
  expect(await screen.findByRole("tooltip")).toHaveTextContent("Ctrl+Shift+B");
  await userEvent.click(button);
  expect(useLayout.getState().listCollapsed).toBe(false);
  expect(list()).toBe(aside);
  expect(expand()).toBeNull();
  // The button is gone, so focus goes to the list it opened instead of the page.
  expect(aside).toHaveFocus();
});

test("자동으로 접힌 목록은 창이 넓어지면 다시 열리고 저장되지 않는다", async () => {
  await agents(1000);
  expect(list()).toBeNull();
  expect(saved()).toMatchObject({ listCollapsed: false });
  expect(saved()).not.toHaveProperty("listAutoCollapsed");
  resize(1200);
  expect(list()).toBeInTheDocument();
  expect(saved()).toMatchObject({ listCollapsed: false });
  resize(1000);
  expect(expand()).toBeInTheDocument();
  resize(1200);
  expect(expand()).toBeNull();
  // Narrowing again collapses again; opening it while narrow keeps it open until the next narrowing.
  resize(1000);
  expect(list()).toBeNull();
  toggleKey();
  expect(list()).toBeInTheDocument();
  resize(1050);
  expect(list()).toBeInTheDocument();
  expect(saved()).toMatchObject({ listCollapsed: false });
});

test("사용자가 접은 목록은 창이 넓어져도 접힌 채다", async () => {
  await agents(1200);
  toggleKey();
  expect(list()).toBeNull();
  resize(1000);
  resize(1200);
  expect(list()).toBeNull();
  expect(expand()).toBeInTheDocument();
  expect(saved()).toMatchObject({ listCollapsed: true });
});

test("직접 접은 뒤 창이 좁아져도 '목록 펼치기' 한 번에 목록이 열린다", async () => {
  await agents(1200);
  toggleKey();
  resize(1000);
  await userEvent.click(expand()!);
  expect(list()).toBeInTheDocument();
  expect(saved()).toMatchObject({ listCollapsed: false });
  resize(1200);
  expect(list()).toBeInTheDocument();
});

test("자동으로 접힐 때 목록 안의 포커스는 '목록 펼치기'로 옮긴다", async () => {
  await agents(1200);
  const grid = within(list()!).getByRole("button", { name: "격자" });
  act(() => grid.focus());
  resize(1000);
  expect(expand()).toHaveFocus();
  // Widening removes the focused button; focus goes into the list it opened.
  resize(1200);
  expect(list()).toHaveFocus();
  const edge = screen.getByRole("separator", { name: "목록 너비" });
  act(() => edge.focus());
  resize(1000);
  expect(expand()).toHaveFocus();
  // A collapse the user asks for moves focus the same way, and Ctrl+Shift+B brings it back.
  await userEvent.click(expand()!);
  act(() => grid.focus());
  toggleKey();
  expect(expand()).toHaveFocus();
  toggleKey();
  expect(list()).toHaveFocus();
});

test("'목록 펼치기'에서 Ctrl+Shift+B로 목록을 열면 포커스가 목록으로 간다", async () => {
  await agents(1200);
  act(() => within(list()!).getByRole("button", { name: "격자" }).focus());
  resize(1000);
  expect(expand()).toHaveFocus();
  toggleKey();
  expect(list()).toHaveFocus();
});

// What the sections that have moved to the one body do. None has yet, so the test moves two.
describe("with the runs and agents sections moved", () => {
  let restore: () => void;
  beforeEach(() => {
    resetWorkbench();
    mounts.clear();
    restore = moveSections("/runs", "/agents");
  });
  afterEach(() => {
    cleanup();
    restore();
    resetWorkbench();
    useCurrentProject.setState({ id: undefined, unlinked: false });
  });
  const press = async (name: "실행" | "에이전트") => {
    await userEvent.click(screen.getByRole("button", { name }));
    await screen.findByText(name === "실행" ? "/runs 목록" : "/agents 목록");
  };
  const open = (id: string) => act(() => void openTarget({ kind: "run", id }));

  test("the sections change the list while the pane stays mounted, and so does the scope", async () => {
    await agents(1280);
    open("r1");
    const pane = screen.getByRole("textbox", { name: "r1 입력" });
    await press("실행");
    expect(screen.getByRole("button", { name: "실행" })).toHaveAttribute("aria-pressed", "true");
    await press("에이전트");
    act(() => useCurrentProject.setState({ id: "p" }));
    expect(screen.getByRole("textbox", { name: "r1 입력" })).toBe(pane);
    expect(mounts.get("r1")).toBe(1);
  });

  test("on a narrow window the list the activity bar unfolded folds again when a target opens", async () => {
    await agents(1000);
    expect(list()).toBeNull();
    await press("실행");
    expect(list()).toBeInTheDocument();
    // Picked in the list: the pane takes the focus, not the button that now stands for the list.
    act(() => screen.getByRole("complementary", { name: "목록" }).focus());
    open("r1");
    expect(list()).toBeNull();
    await waitFor(() => expect(document.querySelector('[data-pane-target="run:r1"]')).toHaveFocus());

    await userEvent.click(expand()!);
    open("r2");
    expect(list()).toBeInTheDocument();

    resize(1000);
    resize(1200);
    resize(1000);
    await press("에이전트");
    resize(1200);
    open("r3");
    expect(list()).toBeInTheDocument();
  });

  test("on a narrow window a double click on a row keeps the tab: the first press does not fold the list", async () => {
    PAGES["/runs"] = {
      ...PAGES["/runs"]!,
      component: () => (
        <button type="button" {...rowOpener({ kind: "run", id: "r1" })}>
          행
        </button>
      ),
    };
    await agents(1000);
    await userEvent.click(screen.getByRole("button", { name: "실행" }));
    const row = await screen.findByRole("button", { name: "행" });
    await userEvent.click(row);
    expect(list()).toBeInTheDocument();
    await userEvent.dblClick(row);
    expect(useWorkbench.getState().layout.tabs).toEqual([expect.not.objectContaining({ preview: true })]);
    expect(list()).toBeNull();
  });

  test("the choice saved across restarts is the user's while the activity bar holds the list open", async () => {
    useLayout.setState({ listCollapsed: true });
    await agents(1000);
    await press("실행");
    expect(list()).toBeInTheDocument();
    expect(saved()).toMatchObject({ listCollapsed: true });
  });

  test.each([false, true])(
    "a project switch keeps the list to be folded again, and the new project's saved fold (%s)",
    async (folded) => {
      writeWorkspace("p", "panels", { listCollapsed: folded });
      await agents(1000);
      await press("실행");
      act(() => useCurrentProject.setState({ id: "p" }));
      expect(list()).toBeInTheDocument();
      open("r1");
      expect(list()).toBeNull();
      expect(readWorkspace("p", "panels")).toMatchObject({ listCollapsed: folded });
    },
  );

  // With the route table of the app: `/agents` and `/source` write their search defaults into the address.
  test.each([
    ["에이전트", "/agents"],
    ["에이전트", "/agents?gateway=ws%3A%2F%2Ffixture"],
    // The address a link was taken out of.
    ["에이전트", "/agents?id=a1"],
    ["소스", "/source"],
    ["소스", "/source?gateway=ws%3A%2F%2Ffixture"],
  ])("the button of the section the window started on (%s, %s) adds no entry", async (name, address) => {
    changeLayout((now) => openPane(now, { kind: "run", id: "r1" }, { place: "tab", show: true }) as typeof now);
    await agents(1000, address);
    const entry = () => window.history.state.__TSR_key;
    const before = entry();
    // Folded, so that the press has the list to bring back.
    act(() => useLayout.setState({ listCollapsed: true }));
    await userEvent.click(screen.getByRole("button", { name }));
    if (name === "에이전트") expect(list()).toBeInTheDocument();
    expect(entry()).toBe(before);
  });
});

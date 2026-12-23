import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { activeSource, useStartArea, useStartSource } from "../shell/startSource";
import { useToasts } from "../ui";
import { focusActiveTab } from "./ContextMenu";
import { KINDS, type PaneKinds } from "./kinds";
import { type Layout, type Pane } from "./layout";
import { openItems, rowOpener, sourceOfEmpty, splitPane, tabMenu, useMoveDialog } from "./menus";
import { closeTargets, openTarget } from "./open";
import { usePane } from "./pane";
import { resetWorkbench, useWorkbench } from "./store";
import { targetKey } from "./target";
import { change, fakeKinds, mounts, renderArea, run, section } from "./test-kinds";

beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  mounts.clear();
  useToasts.setState({ items: [] });
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const layout = () => useWorkbench.getState().layout;
const shape = (pane: Pane): string =>
  pane.kind === "leaf" ? targetKey(pane.target) : `${pane.dir}(${shape(pane.a)} ${shape(pane.b)})`;
const shapes = (now: Layout = layout()) => now.tabs.map((tab) => shape(tab.root));
const term = (id: string) => ({ kind: "terminal", id }) as const;
const tab = (index: number) => screen.getAllByRole("tab")[index]!;
const menuLabels = () => screen.getAllByRole("menuitem").map((item) => item.textContent);
const disabled = () =>
  screen
    .getAllByRole("menuitem")
    .filter((item) => item.hasAttribute("data-disabled"))
    .map((item) => item.textContent);

type User = ReturnType<typeof userEvent.setup>;
/** Opens the menu of `from` with the keyboard and picks `name`. */
async function pick(user: User, from: HTMLElement, name: string) {
  act(() => from.focus());
  await user.keyboard("{Shift>}{F10}{/Shift}");
  await user.click(await screen.findByRole("menuitem", { name }));
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
}
const header = (key: string) => section(key)!.querySelector("header")!;

test("the tab menu lists its items; the ends of the row cannot move further", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  await user.pointer({ keys: "[MouseRight]", target: tab(0) });
  expect(menuLabels()).toEqual([
    "고정",
    "왼쪽으로 옮기기",
    "오른쪽으로 옮기기",
    "다른 탭에 합치기…",
    "오른쪽 분할",
    "아래 분할",
    "닫기",
  ]);
  expect(disabled()).toEqual(["왼쪽으로 옮기기"]);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(tab(0)).toHaveFocus());
});

test("the menu key opens the tab menu; a tab of one pane can leave for a window", async () => {
  const user = userEvent.setup();
  const popout = vi.fn(() => Promise.resolve());
  renderArea({ ...fakeKinds, run: { ...fakeKinds.run!, popout } });
  open(run("A"));
  act(() => tab(0).focus());
  await user.keyboard("{ContextMenu}");
  await user.click(screen.getByRole("menuitem", { name: "새 창으로" }));
  await waitFor(() => expect(popout).toHaveBeenCalledWith(run("A")));
  open(run("B"), { place: "right" });
  await user.pointer({ keys: "[MouseRight]", target: tab(0) });
  expect(screen.queryByRole("menuitem", { name: "새 창으로" })).toBeNull();
  await user.keyboard("{Escape}");
  await user.pointer({ keys: "[MouseRight]", target: header("run:B") });
  expect(screen.getByRole("menuitem", { name: "새 창으로" })).toBeInTheDocument();
});

test("pin by keyboard keeps the focus on the very same tab button, and can be taken back", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  const button = tab(1);
  act(() => button.focus());
  await user.keyboard("{Shift>}{F10}{/Shift}{Enter}");
  await waitFor(() => expect(layout().tabs[0]!.pinned).toBe(true));
  expect(tab(0)).toBe(button);
  expect(button).toHaveFocus();
  await pick(user, button, "고정 해제");
  expect(layout().tabs.some((one) => one.pinned)).toBe(false);
  expect(button).toHaveFocus();
});

test("the tab menu moves its tab left and right", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  open(run("C"));
  await pick(user, tab(0), "오른쪽으로 옮기기");
  expect(shapes()).toEqual(["run:B", "run:A", "run:C"]);
  await pick(user, tab(2), "왼쪽으로 옮기기");
  expect(shapes()).toEqual(["run:B", "run:C", "run:A"]);
});

test("a split from a menu puts the focus in the new pane, not back where the menu was opened", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  await pick(user, tab(0), "오른쪽 분할");
  const root = layout().tabs[0]!.root as Extract<Pane, { kind: "split" }>;
  expect(root.dir).toBe("row");
  const made = targetKey((root.b as Extract<Pane, { kind: "leaf" }>).target);
  await waitFor(() => expect(section(made)).toHaveFocus());
  await pick(user, header("run:A").querySelector("button")!, "아래 분할");
  await waitFor(() => expect(document.activeElement).toHaveAttribute("data-pane-target", layout().tabs[0]!.focused));
  expect(layout().tabs[0]!.focused).toMatch(/^empty:/);
  expect(layout().tabs[0]!.focused).not.toBe(made);
});

test("the pane menu takes a pane out into its own tab, pins and closes", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  await user.click(screen.getAllByRole("button", { name: "실행 칸 메뉴" })[1]!);
  expect(menuLabels()).toEqual(["고정", "칸 옮기기…", "오른쪽 분할", "아래 분할", "새 탭으로 빼기", "칸 닫기"]);
  await user.keyboard("{Escape}");
  await pick(user, section("run:B")!, "새 탭으로 빼기");
  expect(shapes()).toEqual(["run:A", "run:B"]);
  await waitFor(() => expect(section("run:B")).toHaveFocus());
  open(run("C"), { place: "right" });
  await user.pointer({ keys: "[MouseRight]", target: header("run:C") });
  await user.click(screen.getByRole("menuitem", { name: "고정" }));
  await waitFor(() => expect(layout().tabs[0]!.pinned).toBe(true));
  await pick(user, section("run:C")!, "칸 닫기");
  expect(shapes()).toEqual(["run:B", "run:A"]);
  await waitFor(() => expect(section("run:B")).toHaveFocus());
});

test("closing a tab from its menu gives the focus to the active tab", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  await pick(user, tab(0), "닫기");
  expect(shapes()).toEqual(["run:B"]);
  await waitFor(() => expect(tab(0)).toHaveFocus());
});

test("a tab of one shell merged through the dialog gets the focus and is not mounted again", async () => {
  const user = userEvent.setup();
  renderArea();
  open(term("A"));
  open(term("B"));
  const mounted = mounts.get("B");
  await pick(user, tab(1), "다른 탭에 합치기…");
  const dialog = await screen.findByRole("dialog", { name: "다른 탭에 합치기" });
  expect(within(dialog).getByRole("combobox", { name: "옮길 곳" })).toHaveTextContent("터미널 · 터미널");
  expect(within(dialog).getByRole("combobox", { name: "위치" })).toHaveTextContent("오른쪽");
  await user.click(within(dialog).getByRole("button", { name: "옮기기" }));
  await waitFor(() => expect(section("terminal:B")).toHaveFocus());
  expect(shapes()).toEqual(["row(terminal:A terminal:B)"]);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(mounts.get("B")).toBe(mounted);
});

test("a move inside the active tab through the dialog mounts no screen again", async () => {
  const user = userEvent.setup();
  renderArea();
  open(term("A"));
  open(term("B"), { place: "right" });
  const before = new Map(mounts);
  await pick(user, section("terminal:B")!, "칸 옮기기…");
  const dialog = await screen.findByRole("dialog", { name: "칸 옮기기" });
  act(() => within(dialog).getByRole("combobox", { name: "위치" }).focus());
  await user.keyboard("{Enter}");
  await user.click(await screen.findByRole("option", { name: "위" }));
  await user.click(within(dialog).getByRole("button", { name: "옮기기" }));
  await waitFor(() => expect(section("terminal:B")).toHaveFocus());
  expect(shapes()).toEqual(["column(terminal:B terminal:A)"]);
  expect(mounts).toEqual(before);
});

test("the dialog closes and says so when its pane goes; cancelling changes nothing", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  await pick(user, tab(0), "다른 탭에 합치기…");
  const before = layout();
  await user.click(await screen.findByRole("button", { name: "취소" }));
  await waitFor(() => expect(tab(0)).toHaveFocus());
  expect(layout()).toBe(before);
  await pick(user, tab(0), "다른 탭에 합치기…");
  await screen.findByRole("dialog");
  change((now) => ({ ...now, tabs: [now.tabs[1]!], active: now.tabs[1]!.id, recent: [now.tabs[1]!.id] }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["옮길 칸이 없어졌습니다"]);
});

test("an item that needs another pane cannot be used without one", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  await user.pointer({ keys: "[MouseRight]", target: tab(0) });
  expect(disabled()).toEqual(["왼쪽으로 옮기기", "오른쪽으로 옮기기", "다른 탭에 합치기…"]);
});

test("the buttons after [새 탭] split the active pane and need an open tab", async () => {
  const user = userEvent.setup();
  renderArea();
  expect(screen.getByRole("button", { name: "오른쪽 분할" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "아래 분할" })).toBeDisabled();
  open(run("A"));
  await user.click(screen.getByRole("button", { name: "아래 분할" }));
  await waitFor(() => expect(document.activeElement).toHaveAttribute("data-pane-target", layout().tabs[0]!.focused));
  expect(layout().tabs[0]!.root).toMatchObject({ kind: "split", dir: "column" });
});

test("a kind that splits itself is asked to, and no empty pane is opened", () => {
  const split = vi.fn();
  KINDS.run = { icon: null, render: () => null, split };
  try {
    openTarget(run("A"));
    const before = layout();
    splitPane("run:A", "down");
    expect(split).toHaveBeenCalledWith(run("A"), "down");
    expect(layout()).toBe(before);
  } finally {
    delete KINDS.run;
  }
});

test("an empty pane split off a pane with a folder offers that folder while it is active", async () => {
  function Folder() {
    useStartSource("page", { kind: "folder", path: "/work/task" });
    return <input aria-label="작업 입력" />;
  }
  const kinds: PaneKinds = { ...fakeKinds, agent: { icon: <i />, render: () => <Folder /> }, empty: KINDS.empty! };
  renderArea(kinds);
  open({ kind: "agent", id: "T" });
  act(() => splitPane("agent:T", "right"));
  const made = layout().tabs[0]!.focused;
  expect(sourceOfEmpty(made.slice("empty:".length))).toEqual({ kind: "folder", path: "/work/task" });
  expect(activeSource()).toEqual({ kind: "folder", path: "/work/task" });
  // A shell or a list would read it from the pane; once another pane is active it is gone.
  open(run("B"), { place: "right", beside: made });
  expect(activeSource()).toBeUndefined();
});

test("the items of a list row open a tab or split; the active pane cannot go beside itself", () => {
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  const labels = openItems(run("B")).map((item) => [item.label, !!item.disabled, item.afterClose]);
  expect(labels).toEqual([
    ["새 탭에서 열기", false, true],
    ["현재 칸 오른쪽으로", true, true],
    ["현재 칸 아래로", true, true],
  ]);
  act(() => openItems(run("A"))[2]!.onSelect());
  expect(shapes()).toEqual(["column(run:B run:A)"]);
  act(() => openItems(run("C"))[0]!.onSelect());
  expect(shapes()).toEqual(["column(run:B run:A)", "run:C"]);
});

test("a row opens a preview tab with one press and keeps it, with the focus, with two", async () => {
  const user = userEvent.setup();
  renderArea();
  const Row = () => (
    <button type="button" {...rowOpener(run("A"))}>
      행
    </button>
  );
  render(<Row />);
  const row = screen.getByRole("button", { name: "행" });
  await user.click(row);
  expect(layout().tabs[0]!.preview).toBe(true);
  expect(row).toHaveFocus();
  await user.dblClick(row);
  expect(layout().tabs).toHaveLength(1);
  expect(layout().tabs[0]!.preview).toBeUndefined();
  await waitFor(() => expect(section("run:A")).toHaveFocus());
});

test("a menu of a tab that is gone is empty", () => {
  expect(tabMenu("none")).toEqual([]);
});

test("a focused tab that shows no tooltip points at none", () => {
  renderArea();
  open(run("A"));
  act(() => screen.getByRole("tab").focus());
  expect(screen.getByRole("tab")).not.toHaveAttribute("aria-describedby");
});

/** A pane that offers its folder only while it is the active one, as the screens do. */
function Offers({ path }: { path: string }) {
  const { active } = usePane();
  useStartSource("page", active ? { kind: "folder", path } : undefined);
  return <input aria-label={`${path} 입력`} />;
}
const offering: PaneKinds = {
  ...fakeKinds,
  agent: { icon: <i />, render: (target) => <Offers path={`/work/${target.id}`} /> },
  empty: KINDS.empty!,
};
const agent = (id: string) => ({ kind: "agent", id }) as const;
const madeSource = () =>
  sourceOfEmpty(
    layout()
      .tabs.find((tab) => tab.id === layout().active)!
      .focused.slice(6),
  );
const folder = (path: string) => ({ kind: "folder", path });

test("a split from the head button of another pane takes over that pane's folder", async () => {
  const user = userEvent.setup();
  renderArea(offering);
  open(agent("right"));
  open(agent("left"), { place: "right" });
  expect(activeSource()).toEqual(folder("/work/left"));
  await user.click(within(header("agent:right")).getByRole("button", { name: /칸 메뉴$/ }));
  await user.click(screen.getByRole("menuitem", { name: "오른쪽 분할" }));
  await waitFor(() => expect(layout().tabs[0]!.focused).toMatch(/^empty:/));
  expect(madeSource()).toEqual(folder("/work/right"));
});

test("a split of a tab that is not shown takes over the folder of its pane", async () => {
  const user = userEvent.setup();
  renderArea(offering);
  open(agent("behind"));
  open(agent("shown"));
  await user.pointer({ keys: "[MouseRight]", target: tab(0) });
  await user.click(screen.getByRole("menuitem", { name: "아래 분할" }));
  await waitFor(() => expect(layout().tabs[0]!.focused).toMatch(/^empty:/));
  expect(madeSource()).toEqual(folder("/work/behind"));
});

test("a split never takes the bottom shell's folder, and none from a pane without one", async () => {
  const user = userEvent.setup();
  function Bottom() {
    useStartArea("agents");
    useStartSource("bottom", { kind: "terminal", id: "low" });
    return (
      <div data-start-area="bottom">
        <input aria-label="하단 셸" />
      </div>
    );
  }
  render(<Bottom />);
  renderArea(offering);
  open(agent("task"));
  act(() => screen.getByRole("textbox", { name: "하단 셸" }).focus());
  expect(activeSource()).toEqual({ kind: "terminal", id: "low" });
  await user.click(screen.getByRole("button", { name: "오른쪽 분할" }));
  expect(madeSource()).toEqual(folder("/work/task"));
  open(run("plain"));
  act(() => screen.getByRole("textbox", { name: "하단 셸" }).focus());
  await user.click(screen.getByRole("button", { name: "오른쪽 분할" }));
  expect(madeSource()).toBeUndefined();
});

test("a dialog move that changes nothing gives the focus back where it was", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  const before = layout();
  await pick(user, section("run:B")!, "칸 옮기기…");
  await user.click(await screen.findByRole("button", { name: "옮기기" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(section("run:B")).toHaveFocus());
  expect(layout()).toBe(before);
});

test("a dialog move over the limit says so and gives the focus back", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("0"));
  for (let index = 1; index <= 16; index += 1) open(run(`${index}`), { place: "right" });
  open(run("other"));
  await pick(user, tab(1), "다른 탭에 합치기…");
  await screen.findByRole("dialog");
  act(() => useMoveDialog.setState({ to: "run:16" }));
  const before = layout();
  await user.click(screen.getByRole("button", { name: "옮기기" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(tab(1)).toHaveFocus());
  expect(layout()).toBe(before);
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["칸을 더 열 수 없습니다"]);
});

test("the tab's [아래 분할], the pane's [오른쪽 분할] and [아래 분할] split in their direction", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  await pick(user, tab(0), "아래 분할");
  expect(layout().tabs[0]!.root).toMatchObject({ kind: "split", dir: "column", a: { target: run("A") } });
  open(run("B"), { place: "right", beside: "run:A" });
  await pick(user, section("run:B")!, "오른쪽 분할");
  expect(shapes()[0]).toMatch(/^column\(row\(run:A row\(run:B empty:[^ )]+\)\) empty:[^ )]+\)$/);
  await pick(user, section("run:B")!, "아래 분할");
  expect(shapes()[0]).toMatch(/^column\(row\(run:A row\(column\(run:B empty:/);
});

test("[새 창으로] of a pane asks its kind, and a failure is said", async () => {
  const user = userEvent.setup();
  const popout = vi.fn(() => Promise.reject(new Error("no window")));
  renderArea({ ...fakeKinds, run: { ...fakeKinds.run!, popout } });
  open(run("A"));
  open(run("B"), { place: "right" });
  await pick(user, section("run:B")!, "새 창으로");
  expect(popout).toHaveBeenCalledWith(run("B"));
  await waitFor(() =>
    expect(useToasts.getState().items.map((item) => item.title)).toEqual(["새 창을 열지 못했습니다. 다시 시도하세요"]),
  );
});

test("[새 탭에서 열기] leaves the target in a tab of its own", () => {
  renderArea();
  const openInTab = (id: string) => act(() => openItems(run(id))[0]!.onSelect());
  open({ kind: "empty", id: "whole" });
  openInTab("A");
  expect(shapes()).toEqual(["run:A"]);
  open({ kind: "empty", id: "hole" }, { place: "right" });
  openInTab("C");
  expect(shapes()).toEqual(["row(run:A empty:hole)", "run:C"]);
  open(run("D"), { place: "right" });
  openInTab("D");
  expect(shapes()).toEqual(["row(run:A empty:hole)", "run:C", "run:D"]);
});

test("a tab that closes under its open menu takes the menu with it, and the active tab gets the focus", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  await user.pointer({ keys: "[MouseRight]", target: tab(0) });
  expect(screen.getByRole("menu")).toBeInTheDocument();
  change((now) => ({ ...now, tabs: [now.tabs[1]!], recent: [now.tabs[1]!.id] }));
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  await waitFor(() => expect(tab(0)).toHaveFocus());
});

test("a pane that closes under its open menu takes the menu with it, and the active tab gets the focus", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  await user.pointer({ keys: "[MouseRight]", target: header("run:B") });
  act(() => void closeTargets(["run:B"]));
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  await waitFor(() => expect(tab(0)).toHaveFocus());
});

test("a pane that closes under its head's own menu button leaves the focus on the active tab", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  await user.click(within(header("run:B")).getByRole("button", { name: /칸 메뉴$/ }));
  act(() => void closeTargets(["run:B"]));
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  await waitFor(() => expect(tab(0)).toHaveFocus());
});

test("[칸 닫기] from the head's own menu button gives the focus to the pane that stays", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  await user.click(within(header("run:B")).getByRole("button", { name: /칸 메뉴$/ }));
  await user.click(screen.getByRole("menuitem", { name: "칸 닫기" }));
  await waitFor(() => expect(section("run:B")).toBeNull());
  await waitFor(() => expect(section("run:A")).toHaveFocus());
});

test("a menu whose opener is gone leaves the focus to whatever took it while the menu was open", () => {
  renderArea();
  act(() => void openTarget(run("A")));
  const field = screen.getByRole("textbox", { name: "A 입력" });
  act(() => field.focus());
  act(() => focusActiveTab());
  expect(field).toHaveFocus();
  act(() => field.blur());
  act(() => focusActiveTab());
  expect(screen.getByRole("tab")).toHaveFocus();
});

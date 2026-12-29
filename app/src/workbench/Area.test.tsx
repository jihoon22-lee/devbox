import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { create } from "zustand";
import { useToasts } from "../ui";
import { watchInput } from "./input";
import { KINDS } from "./kinds";
import type { Label } from "./labels";
import { closePane, detachPane, findPane, mergeTab, movePane, retarget } from "./layout";
import { closeTargets, newTab, openTarget } from "./open";
import { resetWorkbench, useWorkbench } from "./store";
import { change, fakeKinds, mounts, renderArea, run, section } from "./test-kinds";

// As with the query results, changing a title notifies the row independently of switching tabs.
const useNames = create<Map<string, Label>>(() => new Map());
const rename = (key: string, label: Label) =>
  act(() => useNames.setState((names) => new Map(names).set(key, label), true));
vi.mock("./labels", async (original) => {
  const real = await original<typeof import("./labels")>();
  return {
    ...real,
    useLabels: (targets: Parameters<typeof real.useLabels>[0]) => {
      const labels = real.useLabels(targets);
      const names = useNames();
      for (const [key, label] of names) if (labels.has(key)) labels.set(key, label);
      return labels;
    },
  };
});

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  mounts.clear();
  useNames.setState(new Map(), true);
  useToasts.setState({ items: [] });
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const tabs = () => screen.queryAllByRole("tab");
const layout = () => useWorkbench.getState().layout;

test("a pane stays mounted and keeps its node through splits, moves, merges, retargets and closes", () => {
  renderArea();
  open(run("A"));
  const node = section("run:A")!;
  const parent = node.parentElement!;
  const added: Node[] = [];
  const watch = new MutationObserver((records) => {
    for (const record of records) added.push(...record.addedNodes);
  });
  watch.observe(parent, { childList: true });
  const same = () => {
    for (const record of watch.takeRecords()) added.push(...record.addedNodes);
    expect(section("run:A")).toBe(node);
    expect(node.parentElement).toBe(parent);
    expect(added).not.toContain(node);
    expect(mounts.get("A")).toBe(1);
  };

  open(run("B"), { place: "right" });
  same();
  open(run("C"), { place: "down" });
  same();
  change((l) => movePane(l, "run:C", "run:A", "left"));
  same();
  change((l) => movePane(l, "run:B", "run:A", "up"));
  same();
  // A leaves for a tab of its own and comes back; then another tab joins it.
  change((l) => detachPane(l, "run:A"));
  same();
  change((l) => mergeTab(l, findPane(l, "run:A")!.tab.id, "run:B", "right"));
  same();
  open(run("D"), { show: "behind" });
  change((l) => mergeTab(l, findPane(l, "run:D")!.tab.id, "run:A", "left"));
  same();
  change((l) => retarget(l, "run:A", run("Z")));
  expect(section("run:Z")).toBe(node);
  change((l) => retarget(l, "run:Z", run("A")));
  change((l) => closePane(l, "run:C"));
  same();
  change((l) => closePane(l, "run:B"));
  same();
  change((l) => closePane(l, "run:D"));
  same();
  watch.disconnect();
});

test("only the panes of the active tab are in the document", () => {
  renderArea();
  open(run("A"));
  open(run("B"));
  expect(section("run:B")).not.toBeNull();
  expect(section("run:A")).toBeNull();
  const bar = screen.getByRole("tablist", { name: "열린 탭" });
  expect(within(bar).getAllByRole("tab")).toHaveLength(2);
  const panel = screen.getByRole("tabpanel", { name: "실행" });
  expect(panel).toContainElement(section("run:B"));
  expect(document.querySelectorAll("[data-workbench] [data-tab-id]")).toHaveLength(2);
});

test("tabs with the same title carry the project, then the folder, until one closes", () => {
  rename("run:A", { title: "web", project: "alpha" });
  rename("run:B", { title: "web", project: "beta" });
  renderArea();
  open(run("A"));
  expect(tabs()[0]).toHaveAccessibleName("web");
  open(run("B"));
  expect(tabs().map((tab) => tab.textContent)).toEqual(["web · alpha", "web · beta"]);
  rename("run:B", { title: "web", project: "alpha", folder: "two" });
  rename("run:A", { title: "web", project: "alpha", folder: "one" });
  expect(tabs().map((tab) => tab.textContent)).toEqual(["web · alpha · one", "web · alpha · two"]);
  open(run("A"));
  expect(tabs().map((tab) => tab.textContent)).toEqual(["web · alpha · one", "web · alpha · two"]);
  act(() => screen.getByRole("button", { name: "web · alpha · two 닫기" }).click());
  expect(tabs().map((tab) => tab.textContent)).toEqual(["web"]);
});

test("a tab of several panes counts the others, and each pane has its name and header", () => {
  rename("run:A", { title: "서버", project: "alpha" });
  renderArea();
  open(run("A"));
  expect(screen.queryByRole("button", { name: "서버 칸 닫기" })).toBeNull();
  const content = screen.getByRole("textbox", { name: "A 입력" });
  open(run("B"), { place: "right" });
  expect(screen.getByRole("textbox", { name: "A 입력" })).toBe(content);
  expect(tabs()[0]).toHaveTextContent("서버 +1");
  expect(screen.getByRole("region", { name: "서버 · alpha" })).toBe(section("run:A"));
  expect(section("run:B")).toHaveAttribute("aria-current", "true");
  expect(section("run:B")).toHaveAttribute("data-active");
  expect(section("run:A")).not.toHaveAttribute("aria-current");
  act(() => screen.getByRole("button", { name: "서버 칸 닫기" }).click());
  expect(section("run:A")).toBeNull();
});

test("arrows only move the focus; Enter opens the tab and focuses its pane", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  mounts.clear();
  act(() => tabs()[1]!.focus());
  await user.keyboard("{ArrowLeft}");
  expect(tabs()[0]).toHaveFocus();
  await user.keyboard("{End}");
  expect(tabs()[1]).toHaveFocus();
  await user.keyboard("{Home}");
  expect(mounts.size).toBe(0);
  expect(tabs()[1]).toHaveAttribute("aria-selected", "true");
  await user.keyboard("{Enter}");
  expect(mounts.get("A")).toBe(1);
  expect(tabs()[0]).toHaveAttribute("aria-selected", "true");
  expect(section("run:A")).toHaveFocus();
});

test("Delete closes a tab and focuses the new active one", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"));
  act(() => tabs()[1]!.focus());
  await user.keyboard("{Delete}");
  expect(tabs()).toHaveLength(1);
  expect(tabs()[0]).toHaveFocus();
});

test("the middle button closes a tab, but not a pinned one", () => {
  renderArea();
  open(run("A"));
  open(run("B"));
  const pinned = layout().tabs[0]!.id;
  change((l) => ({ ...l, tabs: l.tabs.map((tab) => (tab.id === pinned ? { ...tab, pinned: true } : tab)) }));
  expect(tabs()[0]).toHaveAttribute("aria-label", "실행");
  expect(tabs()[0]).toHaveTextContent("");
  expect(screen.getAllByRole("button", { name: /닫기$/ })).toHaveLength(1);
  const middle = (node: Element) => fireEvent(node, new MouseEvent("auxclick", { bubbles: true, button: 1 }));
  middle(tabs()[0]!);
  expect(tabs()).toHaveLength(2);
  middle(tabs()[1]!);
  expect(tabs()).toHaveLength(1);
});

test("a double click keeps a preview tab, so the next preview opens a new one", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"), { place: "preview" });
  expect(tabs()[0]!.closest("[data-preview]")).not.toBeNull();
  await user.dblClick(tabs()[0]!);
  expect(tabs()[0]!.closest("[data-preview]")).toBeNull();
  open(run("B"), { place: "preview" });
  expect(tabs()).toHaveLength(2);
});

test("a shell or a page asked for as a preview is an ordinary tab", () => {
  renderArea();
  open({ kind: "terminal", id: "t" }, { place: "preview" });
  open({ kind: "page", name: "settings" }, { place: "preview" });
  expect(layout().tabs.map((tab) => !!tab.preview)).toEqual([false, false]);
});

test("typing or pasting in a preview pane keeps its tab; Ctrl+C and arrows do not", async () => {
  const stop = watchInput(window);
  const user = userEvent.setup();
  renderArea();
  const italic = () => !!tabs()[0]!.closest("[data-preview]");
  open(run("A"), { place: "preview" });
  const field = screen.getByRole("textbox", { name: "A 입력" });
  await user.click(field);
  await user.keyboard("{Control>}c{/Control}{ArrowLeft}{Shift>}{/Shift}{Escape}{Tab}");
  expect(italic()).toBe(true);
  await user.click(field);
  await user.keyboard("x");
  expect(italic()).toBe(false);
  open(run("B"), { place: "preview" });
  expect(tabs()).toHaveLength(2);
  fireEvent.paste(screen.getByRole("textbox", { name: "B 입력" }));
  expect(layout().tabs.some((tab) => tab.preview)).toBe(false);
  open(run("C"), { place: "preview" });
  fireEvent.compositionStart(screen.getByRole("textbox", { name: "C 입력" }));
  fireEvent.compositionEnd(screen.getByRole("textbox", { name: "C 입력" }));
  expect(layout().tabs.some((tab) => tab.preview)).toBe(false);
  stop();
});

test("with no tab the first screen is shown and none is made", () => {
  renderArea();
  expect(screen.getByRole("button", { name: "새 노트" })).toBeVisible();
  expect(layout().tabs).toHaveLength(0);
  expect(screen.getByRole("button", { name: "새 탭" })).toBeVisible();
});

test("the new tab button opens an empty pane, and only focuses the one that is already alone", () => {
  renderArea(KINDS);
  act(() => screen.getByRole("button", { name: "새 탭" }).click());
  expect(tabs()).toHaveLength(1);
  expect(tabs()[0]).toHaveTextContent("첫 화면");
  const only = document.querySelector<HTMLElement>('[data-pane-target^="empty:"]')!;
  const first = within(only).getByRole("button", { name: "새 에이전트 작업 Ctrl+Shift+N" });
  expect(first).toHaveFocus();
  act(() => screen.getByRole("button", { name: "새 탭" }).focus());
  act(() => newTab());
  expect(tabs()).toHaveLength(1);
  expect(first).toHaveFocus();
  // The bar never scrolls the button away.
  expect(screen.getByRole("tablist")).not.toContainElement(screen.getByRole("button", { name: "새 탭" }));
});

test("a kind that cannot be drawn keeps its place and can be closed", () => {
  renderArea();
  open({ kind: "unknown", raw: { kind: "later" } });
  expect(screen.getByText("이 버전에서는 열 수 없는 탭입니다")).toBeVisible();
  expect(screen.getByText("새 버전에서 만든 탭이라 자리만 두었습니다.")).toBeVisible();
  act(() => screen.getByRole("button", { name: "닫기" }).click());
  expect(tabs()).toHaveLength(0);
  open({ kind: "container", id: "c" });
  expect(screen.getByText("이 버전에서는 열 수 없는 탭입니다")).toBeVisible();
});

test("a pane that throws shows the failure alone; its neighbour keeps what was typed", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  const user = userEvent.setup();
  function Broken(): never {
    throw Error("broken");
  }
  renderArea({ ...fakeKinds, container: { icon: <i />, render: () => <Broken /> } });
  open(run("A"));
  await user.type(screen.getByRole("textbox", { name: "A 입력" }), "남는 글");
  open({ kind: "container", id: "c" }, { place: "right" });
  const failed = within(section("container:c")!);
  expect(failed.getByText("화면을 표시하지 못했습니다")).toBeVisible();
  expect(screen.getAllByRole("alert")).toHaveLength(1);
  expect(screen.getByRole("textbox", { name: "A 입력" })).toHaveValue("남는 글");
  expect(screen.getByRole("tablist")).toBeVisible();
  await user.click(failed.getByRole("button", { name: "닫기" }));
  expect(section("container:c")).toBeNull();
});

test("the limits are told and nothing opens", async () => {
  for (let i = 0; i < 64; i++) openTarget(run(`r${i}`), { show: "behind" });
  expect(openTarget(run("more"))).toBe(false);
  expect(useToasts.getState().items.at(-1)).toMatchObject({
    title: "탭을 더 열 수 없습니다",
    body: "쓰지 않는 탭을 닫으세요.",
  });
  resetWorkbench();
  openTarget(run("p"));
  for (let i = 0; i < 15; i++) openTarget(run(`p${i}`), { place: "right" });
  for (let i = 15; i < 40; i++) if (!openTarget(run(`p${i}`), { place: "right", beside: "run:p" })) break;
  expect(useToasts.getState().items.at(-1)).toMatchObject({
    title: "칸을 더 열 수 없습니다",
    body: "쓰지 않는 칸을 닫으세요.",
  });
  expect(await closeTargets(["run:p"])).toBe(true);
});

test("a popout opens nothing", () => {
  window.history.pushState({}, "", "/popout/agent/x");
  expect(openTarget(run("A"))).toBe(false);
  window.history.pushState({}, "", "/");
  expect(layout().tabs).toHaveLength(0);
});

test("the body counts a pane as visible only while it is drawn in the active tab", async () => {
  const { isPaneVisible } = await import("./open");
  openTarget(run("A"), { show: "behind" });
  expect(isPaneVisible("run:A")).toBe(false);
  const view = renderArea();
  expect(isPaneVisible("run:A")).toBe(true);
  open(run("B"));
  expect(isPaneVisible("run:A")).toBe(false);
  const state = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  expect(isPaneVisible("run:B")).toBe(false);
  state.mockRestore();
  view.unmount();
  expect(isPaneVisible("run:B")).toBe(false);
});

test("with no tab open nothing is visible", async () => {
  const { isPaneVisible } = await import("./open");
  renderArea();
  expect(isPaneVisible("agent:gone")).toBe(false);
  open(run("A"));
  expect(isPaneVisible("agent:gone")).toBe(false);
});

test("the dividers are named and move by keys", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  open(run("C"), { place: "down" });
  const width = screen.getByRole("separator", { name: "칸 너비" });
  expect(screen.getByRole("separator", { name: "칸 높이" })).toHaveAttribute("aria-orientation", "horizontal");
  act(() => width.focus());
  await user.keyboard("{ArrowRight}");
  expect(width).toHaveAttribute("aria-valuenow", "55");
  await user.keyboard("{Home}");
  expect(width).toHaveAttribute("aria-valuenow", "15");
  await user.keyboard("{End}");
  expect(width).toHaveAttribute("aria-valuenow", "85");
  await user.keyboard("{ArrowLeft}");
  expect(width).toHaveAttribute("aria-valuenow", "80");
});

test("moving a divider does not draw the content of a pane again", async () => {
  const user = userEvent.setup();
  const drawn = vi.fn();
  function Counted({ id }: { id: string }) {
    drawn(id);
    return <p>{id}</p>;
  }
  renderArea({ run: { icon: <i />, render: (target) => <Counted id={target.id} /> } });
  open(run("A"));
  open(run("B"), { place: "right" });
  drawn.mockClear();
  act(() => screen.getByRole("separator").focus());
  await user.keyboard("{ArrowRight}{ArrowRight}");
  expect(screen.getByRole("separator")).toHaveAttribute("aria-valuenow", "60");
  expect(drawn).not.toHaveBeenCalled();
});

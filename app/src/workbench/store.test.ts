import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { useCurrentProject } from "../features/projects/store";
import { setWorkspaceEnabled, writeWorkspace } from "../features/projects/workspace";
import { emptyTabs, reduceTabs } from "../features/source/editor/tabs";
import { saveFileTabs } from "../features/source/editor/workspace";
import { emptyLayout as emptyOld, openTab, splitActive, useTerminalLayout } from "../features/terminal/store";
import { useToasts } from "../ui";
import * as old from "./importOld";
import { activePane, closePane, emptyLayout, type Layout, openPane, targetsIn } from "./layout";
import { SAVED_KEY, UNREADABLE_KEY } from "./saved";
import { changeLayout, resetWorkbench, startWorkbench, useWorkbench } from "./store";
import { type Target, targetKey } from "./target";
import { checkLayout } from "./test-layout";

const t = (id: string): Target => ({ kind: "terminal", id });
const layout = () => useWorkbench.getState().layout;
const names = (value: Layout) =>
  value.tabs.map((tab) => targetsIn(tab.root).map((x) => (x.kind === "document" ? x.path : (x as { id: string }).id)));
const saved = () => localStorage.getItem(SAVED_KEY)!;
const microtask = () => Promise.resolve();
const open = (target: Target, place: "tab" | "preview" | "right" = "tab") =>
  changeLayout((now) => openPane(now, target, { place, show: true }));
/** The next start of the app: nothing in memory, the storage as it was left. */
function restart() {
  resetWorkbench();
  startWorkbench();
  checkLayout(layout());
}

const OLD_KEYS = [
  "devbox.terminalLayout",
  "devbox.workspace.v1.files.p1",
  "devbox.workspace.v1.run.p1",
  "devbox.lastSection",
  "devbox.currentProject",
];
const oldText = () => OLD_KEYS.map((key) => localStorage.getItem(key));

/** What 1.0.5 left behind, written by the code that still writes it. */
async function install(project: string | undefined, all = false) {
  const none = openTab(openTab(emptyOld(), "shared"), "loose");
  const one = splitActive(openTab(emptyOld(), "shared"), "shared", "api", "row");
  const two = openTab(openTab(emptyOld(), "web"), "shared");
  // Starts with a shell that "none" lacks, and shows it, so that the order of the two can be told.
  const every = openTab(["everything", "shared", "loose"].reduce(openTab, emptyOld()), "everything");
  // 1.0.5 had no "all" scope; its persisted state is exactly `byProject`.
  useTerminalLayout.setState({
    byProject: { none, "project:p1": one, "project:p2": two, ...(all ? { all: every } : {}) },
  });
  const files = (["a.ts", "b.ts", "c.ts"] as const).reduce(
    (tabs, path) => reduceTabs(tabs, { type: "open", key: { root: "project:p1", path }, pinned: true }),
    emptyTabs(),
  );
  saveFileTabs("project:p1", files);
  writeWorkspace("p1", "run", { runId: "run-1" });
  localStorage.setItem("devbox.lastSection", "/terminal");
  // 1.0.5 saved only the ID.
  localStorage.setItem("devbox.currentProject", JSON.stringify({ state: project ? { id: project } : {}, version: 0 }));
  await useCurrentProject.persist.rehydrate();
}

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  setWorkspaceEnabled(true);
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useToasts.setState({ items: [] });
});
afterEach(() => resetWorkbench());

describe("the first start after 1.0.5", () => {
  test.each([
    [
      "a chosen project",
      "p1",
      "terminal:shared",
      [["shared", "api"], ["loose"], ["web"], ["a.ts"], ["b.ts"], ["c.ts"], ["run-1"]],
    ],
    ["no chosen project", undefined, "terminal:loose", [["shared"], ["loose"], ["api"], ["web"]]],
  ])("imports the layout with %s", async (_, project, active, expected) => {
    await install(project);
    const before = oldText();
    const read = vi.spyOn(old, "readOld");
    startWorkbench();
    checkLayout(layout());
    expect(names(layout())).toEqual(expected);
    expect(targetKey(activePane(layout())!)).toBe(active);
    expect(oldText()).toEqual(before);
    expect(JSON.parse(saved()).tabs).toHaveLength(expected.length);
    expect(read).toHaveBeenCalledTimes(1);

    const written = saved();
    restart();
    expect(read).toHaveBeenCalledTimes(1);
    expect(names(layout())).toEqual(expected);
    expect(saved()).toBe(written);
    expect(oldText()).toEqual(before);
  });

  test("with an all layout its tabs come first and a shell of none has one pane", async () => {
    await install(undefined, true);
    startWorkbench();
    checkLayout(layout());
    expect(names(layout())).toEqual([["everything"], ["shared"], ["loose"], ["api"], ["web"]]);
    expect(targetKey(activePane(layout())!)).toBe("terminal:everything");
  });

  test("70 old layouts open 64 without a notice", () => {
    useTerminalLayout.setState({
      byProject: Object.fromEntries(
        Array.from({ length: 70 }, (_, index) => [`project:p${index}`, openTab(emptyOld(), `s${index}`)]),
      ),
    });
    startWorkbench();
    checkLayout(layout());
    expect(layout().tabs).toHaveLength(64);
    expect(useToasts.getState().items).toEqual([]);
  });
});

describe("restoring", () => {
  test("reads what was saved", async () => {
    startWorkbench();
    open(t("A"));
    open(t("B"), "right");
    await microtask();
    restart();
    expect(names(layout())).toEqual([["A", "B"]]);
    expect(targetKey(activePane(layout())!)).toBe("terminal:B");
  });

  test("an unreadable value is set aside, the old layout is imported and a notice says so", () => {
    useTerminalLayout.setState({ byProject: { none: openTab(emptyOld(), "A") } });
    const broken = '{"version":2,"tabs":[]}';
    localStorage.setItem(SAVED_KEY, broken);
    startWorkbench();
    checkLayout(layout());
    expect(localStorage.getItem(UNREADABLE_KEY)).toBe(broken);
    expect(names(layout())).toEqual([["A"]]);
    expect(JSON.parse(saved()).version).toBe(1);
    expect(useToasts.getState().items).toMatchObject([
      {
        tone: "warn",
        title: "저장한 탭 배치를 읽지 못했습니다",
        body: "셸과 작업은 그대로 있습니다. 목록에서 다시 여세요.",
      },
    ]);
  });

  test("an unreadable value that cannot be set aside is not written over", async () => {
    localStorage.setItem(SAVED_KEY, "{");
    const set = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("quota");
    });
    startWorkbench();
    set.mockRestore();
    open(t("A"));
    await microtask();
    expect(saved()).toBe("{");
  });

  test("an unknown kind stays in the saved text after its neighbour closes", async () => {
    const newer = { kind: "chat", thread: "7" };
    const root = {
      kind: "split",
      dir: "row",
      ratio: 0.5,
      a: { kind: "leaf", target: newer },
      b: { kind: "leaf", target: t("A") },
    };
    localStorage.setItem(
      SAVED_KEY,
      JSON.stringify({ version: 1, active: "1", tabs: [{ id: "1", focused: "", root }] }),
    );
    startWorkbench();
    changeLayout((now) => closePane(now, "terminal:A"));
    await microtask();
    expect(JSON.parse(saved()).tabs[0].root).toEqual({ kind: "leaf", target: newer });
  });
});

describe("saving", () => {
  test("a preview tab that is active is not saved", async () => {
    startWorkbench();
    open(t("A"));
    open(t("B"));
    open(t("A"));
    open(t("P"), "preview");
    await microtask();
    const [a] = layout().tabs;
    expect(JSON.parse(saved()).active).toBe(a!.id);
    restart();
    expect(names(layout())).toEqual([["A"], ["B"]]);
  });

  test("with the preference off only shells are written, at once", async () => {
    startWorkbench();
    open(t("A"));
    open({ kind: "run", id: "r" }, "right");
    open({ kind: "document", root: "vault", path: "a.md" });
    await microtask();
    const everything = saved();
    setWorkspaceEnabled(false);
    expect(JSON.parse(saved()).tabs).toHaveLength(1);
    expect(JSON.parse(saved()).tabs[0].root).toEqual({ kind: "leaf", target: t("A") });
    expect(names(layout())).toEqual([["A", "r"], ["a.md"]]);
    setWorkspaceEnabled(true);
    expect(saved()).toBe(everything);
  });

  test("five changes in one event write once, and no change calls no one", async () => {
    startWorkbench();
    const set = vi.spyOn(Storage.prototype, "setItem");
    for (const id of ["1", "2", "3", "4", "5"]) open(t(id));
    expect(set).not.toHaveBeenCalled();
    await microtask();
    expect(set).toHaveBeenCalledTimes(1);
    const listener = vi.fn();
    const off = useWorkbench.subscribe(listener);
    expect(changeLayout((now) => now)).toBeUndefined();
    open(t("5"));
    expect(listener).not.toHaveBeenCalled();
    off();
    await microtask();
    expect(set).toHaveBeenCalledTimes(1);
  });

  test("a refusal is returned and changes nothing", () => {
    for (let index = 0; index < 64; index++) open(t(`${index}`));
    const before = layout();
    expect(open(t("new"))).toBe("tabs");
    expect(layout()).toBe(before);
  });

  test("what is left is written when the page hides", () => {
    startWorkbench();
    open(t("A"));
    window.dispatchEvent(new Event("pagehide"));
    expect(JSON.parse(saved()).tabs).toHaveLength(1);
  });

  test("a second start is the same as one", async () => {
    const read = vi.spyOn(old, "readOld");
    const stop = startWorkbench();
    open(t("A"));
    expect(startWorkbench()).toBe(stop);
    expect(read).toHaveBeenCalledTimes(1);
    expect(names(layout())).toEqual([["A"]]);
    stop();
    const written = saved();
    open(t("B"));
    await microtask();
    expect(saved()).toBe(written);
  });

  test("works in memory when the storage throws", async () => {
    for (const method of ["getItem", "setItem"] as const)
      vi.spyOn(Storage.prototype, method).mockImplementation(() => {
        throw new Error("blocked");
      });
    expect(() => startWorkbench()).not.toThrow();
    open(t("A"));
    await microtask();
    window.dispatchEvent(new Event("pagehide"));
    expect(names(layout())).toEqual([["A"]]);
  });

  test("reset empties the layout or sets the given one", () => {
    open(t("A"));
    const given = layout();
    resetWorkbench();
    expect(layout()).toEqual(emptyLayout());
    resetWorkbench(given);
    expect(layout()).toBe(given);
  });
});

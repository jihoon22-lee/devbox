import { beforeEach, describe, expect, test } from "vitest";
import { useTerminalFocus } from "./focus";
import {
  activeSession,
  carryTab,
  closePane,
  emptyLayout,
  moveToSplit,
  openTab,
  projectKey,
  prune,
  sanitizeProjects,
  scopeKey,
  sessionsIn,
  setRatio,
  splitActive,
  type Tab,
  titleOf,
  useTerminalLayout,
} from "./store";

describe("terminal layouts", () => {
  test("open, nest splits, close and prune while repairing active tabs", () => {
    let layout = openTab(emptyLayout(), "s1");
    layout = splitActive(layout, "s1", "s2", "row");
    layout = splitActive(layout, "s2", "s3", "column");
    expect(sessionsIn(layout.tabs[0]!.root)).toEqual(["s1", "s2", "s3"]);
    layout = closePane(layout, "s2");
    expect(sessionsIn(layout.tabs[0]!.root)).toEqual(["s1", "s3"]);
    layout = openTab(layout, "s4");
    layout = prune(layout, new Set(["s1", "s4"]));
    expect(layout.tabs.map((tab) => sessionsIn(tab.root))).toEqual([["s1"], ["s4"]]);
    layout = closePane(layout, "s4");
    expect(layout.active).toBe(layout.tabs[0]!.id);
  });
  test("duplicates focus their tab and a disappeared split target keeps the new session", () => {
    let layout = openTab(openTab(emptyLayout(), "s1"), "s2");
    layout = splitActive(layout, "s1", "s2", "row");
    expect(layout.tabs).toHaveLength(2);
    expect(layout.active).toBe(layout.tabs[1]!.id);
    layout = splitActive(layout, "missing", "s3", "column");
    expect(sessionsIn(layout.tabs[2]!.root)).toEqual(["s3"]);
  });
  test("nested ratios clamp and titles count panes", () => {
    let layout = splitActive(openTab(emptyLayout(), "s1"), "s1", "s2", "row");
    layout = splitActive(layout, "s2", "s3", "column");
    layout = setRatio(layout, layout.tabs[0]!.id, ["b"], 20);
    expect(layout.tabs[0]!.root).toMatchObject({ ratio: 0.5, b: { ratio: 0.85 } });
    expect(titleOf(layout.tabs[0]!, [{ id: "s1", title: "app" }])).toBe("app +2");
  });
  test("untrusted persisted layouts discard malformed, duplicate and excessively deep trees", () => {
    const leaf = { kind: "leaf", session: "s1" };
    let deep: unknown = leaf;
    for (let index = 0; index < 40; index++) deep = { kind: "split", dir: "row", ratio: 0.5, a: deep, b: leaf };
    const projects = sanitizeProjects({
      p: {
        active: "missing",
        tabs: [
          { id: "one", root: { kind: "split", dir: "row", ratio: 100, a: leaf, b: { kind: "leaf", session: "s2" } } },
          { id: "two", root: leaf },
          { id: "bad", root: deep },
        ],
      },
      broken: null,
    });
    expect(projects.p!.tabs).toHaveLength(1);
    expect(projects.p!.active).toBe("one");
    expect(projects.p!.tabs[0]!.root).toMatchObject({ ratio: 0.85 });
    expect(projects.broken).toBeUndefined();
  });
  test("moveToSplit merges an existing session into a split and prunes empty source tabs", () => {
    let layout = openTab(openTab(emptyLayout(), "s1"), "s2");
    expect(layout.tabs).toHaveLength(2);
    const merged = moveToSplit(layout, "s2", "s1", "row");
    expect(merged.tabs).toHaveLength(1);
    expect(merged.active).toBe(merged.tabs[0]!.id);
    expect(merged.tabs[0]!.root).toMatchObject({
      kind: "split",
      dir: "row",
      a: { session: "s1" },
      b: { session: "s2" },
    });
    // Moving onto self or a missing target is a safe no-op.
    expect(moveToSplit(merged, "s1", "s1", "column")).toBe(merged);
    expect(moveToSplit(merged, "s2", "missing", "column")).toBe(merged);
  });
});

const leaf = (session: string) => ({ kind: "leaf" as const, session });
const tab = (id: string, ...sessions: string[]): Tab => ({
  id,
  root: sessions
    .slice(1)
    .reduce<Tab["root"]>(
      (root, session) => ({ kind: "split", dir: "row", ratio: 0.3, a: root, b: leaf(session) }),
      leaf(sessions[0]!),
    ),
});

test("each scope has its own layout key", () => {
  expect(scopeKey({ kind: "all" })).toBe("all");
  expect(scopeKey({ kind: "unlinked" })).toBe("none");
  expect(scopeKey({ kind: "project", id: "a" })).toBe(projectKey("a"));
});

describe("carryTab", () => {
  test("appends the tab under its own ID and activates it", () => {
    const moving = tab("m", "s1", "s2");
    const result = carryTab({ tabs: [tab("x", "s9")], active: "x" }, moving);
    expect(result).toEqual({ tabs: [tab("x", "s9"), moving], active: "m" });
  });
  test("leaves a wider split that already holds every carried shell", () => {
    const target = { tabs: [tab("x", "s9"), tab("wide", "s1", "s2")], active: "x" };
    const result = carryTab(target, tab("m", "s1"));
    expect(result.tabs).toBe(target.tabs);
    expect(result.active).toBe("wide");
  });
  test("replaces a tab of the same shells in place so only one remains", () => {
    const target = { tabs: [tab("x", "s9"), tab("old", "s1"), tab("y", "s8")], active: "x" };
    const moving = tab("m", "s1");
    expect(carryTab(target, moving)).toEqual({ tabs: [tab("x", "s9"), moving, tab("y", "s8")], active: "m" });
  });
  test("takes the carried shells out of other tabs and keeps their other panes", () => {
    const target = { tabs: [tab("a", "s9"), tab("b", "s1", "s7"), tab("c", "s3")], active: "a" };
    const result = carryTab(target, tab("m", "s1", "s3"));
    expect(result.tabs.map((item) => [item.id, sessionsIn(item.root)])).toEqual([
      ["a", ["s9"]],
      ["m", ["s1", "s3"]],
      ["b", ["s7"]],
    ]);
    expect(result.active).toBe("m");
  });
  test("a remaining tab with the same ID takes a new one", () => {
    const result = carryTab({ tabs: [tab("m", "s1", "s2")], active: "m" }, tab("m", "s1", "s3"));
    expect(result.tabs.map((item) => sessionsIn(item.root))).toEqual([["s1", "s3"], ["s2"]]);
    expect(result.tabs[0]!.id).toBe("m");
    expect(result.tabs[1]!.id).not.toBe("m");
    expect(result.active).toBe("m");
  });
});

describe("saved layouts and the focused shell", () => {
  beforeEach(() => {
    localStorage.clear();
    useTerminalLayout.setState({ byProject: {} });
    useTerminalFocus.setState({ byProject: {}, cwd: {}, bells: {} });
  });
  const save = (byProject: unknown) =>
    localStorage.setItem("devbox.terminalLayout", JSON.stringify({ version: 0, state: { byProject } }));
  const stored = () => JSON.parse(localStorage.getItem("devbox.terminalLayout")!).state.byProject;

  test("a layout saved before everything had its own shows the unlinked tabs there, once", async () => {
    save({ none: { tabs: [tab("m", "s1")], active: "m" } });
    await useTerminalLayout.persist.rehydrate();
    expect(useTerminalLayout.getState().byProject.all).toEqual({ tabs: [tab("m", "s1")], active: "m" });
    useTerminalLayout.getState().update("none", (layout) => openTab(layout, "s2"));
    await useTerminalLayout.persist.rehydrate();
    expect(useTerminalLayout.getState().byProject.all!.tabs).toEqual([tab("m", "s1")]);
  });
  test("nothing saved leaves everything empty, not a later copy of the unlinked tabs", async () => {
    await useTerminalLayout.persist.rehydrate();
    expect(useTerminalLayout.getState().byProject.all).toEqual({ tabs: [] });
    useTerminalLayout.getState().update("none", (layout) => openTab(layout, "s1"));
    expect(stored().all).toEqual({ tabs: [] });
  });
  test("the focused shell of the active tab, or else its first pane", () => {
    expect(activeSession("none")).toBeUndefined();
    useTerminalLayout.setState({ byProject: { none: { tabs: [tab("m", "s1", "s2")], active: "m" } } });
    expect(activeSession("none")).toBe("s1");
    useTerminalFocus.getState().focus("none", "s2");
    expect(activeSession("none")).toBe("s2");
    useTerminalFocus.getState().focus("none", "elsewhere");
    expect(activeSession("none")).toBe("s1");
  });
});

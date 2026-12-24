import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { useCurrentProject } from "../features/projects/store";
import { setWorkspaceEnabled, writeWorkspace } from "../features/projects/workspace";
import { emptyTabs, reduceTabs, type Tabs } from "../features/source/editor/tabs";
import { importOld, type OldState, readOld, sanitizeProjects } from "./importOld";
import { activePane, type Layout, LIMITS, targetsIn } from "./layout";
import { targetKey } from "./target";
import { checkLayout } from "./test-layout";

type OldPane = OldState["layouts"][string]["tabs"][number]["root"];
const s = (session: string): OldPane => ({ kind: "leaf", session });
const both = (a: OldPane, b: OldPane): OldPane => ({ kind: "split", dir: "column", ratio: 0.3, a, b });
const one = (...tabs: [string, OldPane][]) => ({
  tabs: tabs.map(([id, root]) => ({ id, root })),
  active: tabs[0]?.[0],
});
const old = (state: Partial<OldState>): OldState => ({ layouts: {}, scope: "all", section: "/terminal", ...state });
function imported(state: Partial<OldState>): Layout {
  const layout = importOld(old(state));
  checkLayout(layout);
  return layout;
}
const names = (layout: Layout) =>
  layout.tabs.map((tab) => targetsIn(tab.root).map((x) => (x.kind === "document" ? x.path : (x as { id: string }).id)));
const shown = (layout: Layout) => targetKey(activePane(layout)!);

/** Two groups: three files left, two right; the right group has the focus. */
function files(): Tabs {
  const root = "project:p";
  return (
    [
      ["l1", 0],
      ["l2", 0],
      ["r1", 1],
      ["r2", 1],
      ["l3", 0],
    ] as const
  ).reduce(
    (tabs, [path, group]) => reduceTabs(tabs, { type: "open", key: { root, path }, pinned: path !== "l3", group }),
    emptyTabs(),
  );
}

describe("importOld", () => {
  test("two file groups become one split tab and one tab for each other file", () => {
    const layout = imported({ scope: "project:p", files: files(), section: "/source" });
    expect(names(layout)).toEqual([["l3", "r2"], ["l1"], ["l2"], ["r1"]]);
    expect(layout.tabs[0]!.root).toMatchObject({ kind: "split", dir: "row", ratio: 0.5 });
    expect(layout.tabs.every((tab) => !tab.preview && !tab.pinned)).toBe(true);
    expect(layout.active).toBe(layout.tabs[0]!.id);
    // The group that had the focus is the one last opened into: the left one, with l3.
    expect(shown(layout)).toBe(targetKey({ kind: "document", root: "project:p", path: "l3" }));
  });

  test("the active file of the active group has the focus", () => {
    const tabs = reduceTabs(files(), { type: "activate", id: files().active[1]! });
    const layout = imported({ scope: "project:p", files: tabs, section: "/source" });
    expect(shown(layout)).toBe(targetKey({ kind: "document", root: "project:p", path: "r2" }));
  });

  test("one group alone gives one tab for each file", () => {
    const tabs = reduceTabs(
      reduceTabs(emptyTabs(), { type: "open", key: { root: "project:p", path: "a" }, pinned: true }),
      { type: "open", key: { root: "project:p", path: "b" }, pinned: true },
    );
    expect(names(imported({ files: tabs }))).toEqual([["a"], ["b"]]);
  });

  test("the start section only chooses the active tab", () => {
    const state: Partial<OldState> = {
      scope: "project:p",
      layouts: { "project:p": { tabs: one(["1", s("A")], ["2", s("B")]).tabs, active: "2" } },
      files: files(),
      run: "r9",
    };
    expect(shown(imported({ ...state, section: "/runs" }))).toBe("run:r9");
    expect(shown(imported({ ...state, section: "/agents" }))).toBe("terminal:B");
    expect(shown(imported({ ...state, section: "/terminal" }))).toBe("terminal:B");
    expect(names(imported({ ...state, section: "/runs" }))).toEqual(names(imported(state)));
  });

  test("without the chosen target the first tab is active", () => {
    const layouts = { none: one(["1", s("A")]) };
    for (const section of ["/source", "/runs"]) expect(shown(imported({ layouts, section }))).toBe("terminal:A");
    expect(shown(imported({ scope: "project:gone", layouts }))).toBe("terminal:A");
  });

  test("the current scope comes first, then all, none and the projects as saved", () => {
    const layouts = {
      "project:b": one(["b", s("B")]),
      none: one(["n", s("N")]),
      "project:a": one(["a", s("A")]),
      all: one(["all", s("ALL")]),
    };
    expect(names(imported({ scope: "project:a", layouts }))).toEqual([["A"], ["ALL"], ["N"], ["B"]]);
    expect(names(imported({ scope: "none", layouts }))).toEqual([["N"], ["ALL"], ["B"], ["A"]]);
  });

  test("a shell that came before leaves the later tab, and a repeated tab id is renewed", () => {
    const layout = imported({
      scope: "none",
      layouts: {
        none: one(["same", both(s("A"), s("B"))]),
        "project:p": one(["gone", s("A")], ["same", both(s("B"), s("C"))]),
      },
    });
    expect(names(layout)).toEqual([["A", "B"], ["C"]]);
    expect(layout.tabs[0]!.id).toBe("same");
    expect(layout.tabs[1]!.id).not.toBe("same");
    expect(layout.tabs[0]!.root).toMatchObject({ dir: "column", ratio: 0.3 });
  });

  test("what is over the limits is not opened", () => {
    const layouts = Object.fromEntries(
      Array.from({ length: 70 }, (_, index) => [`project:${index}`, one([`${index}`, s(`${index}`)])]),
    );
    expect(imported({ layouts }).tabs).toHaveLength(LIMITS.tabs);
    const wide = Object.fromEntries(
      Array.from({ length: 10 }, (_, at) => {
        let root = s(`${at}-0`);
        for (let index = 1; index < 16; index++) root = both(root, s(`${at}-${index}`));
        return [`project:${at}`, one([`${at}`, root])];
      }),
    );
    expect(names(imported({ layouts: wide })).flat()).toHaveLength(LIMITS.panes);
  });
});

describe("sanitizeProjects", () => {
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
});

describe("readOld", () => {
  beforeEach(() => {
    localStorage.clear();
    setWorkspaceEnabled(true);
    useCurrentProject.setState({ id: undefined, unlinked: false });
  });
  afterEach(() => useCurrentProject.setState({ id: undefined, unlinked: false }));

  test("reads nothing from an empty storage", () => {
    expect(readOld()).toEqual({ layouts: {}, scope: "all", section: "/agents" });
  });

  test("names the scope, and reads the run only of a project and no files yet", () => {
    writeWorkspace("p", "run", { runId: "r1" });
    writeWorkspace("p", "files", { group: 0, tabs: [{ path: "a", group: 0, pinned: true, active: true }] });
    useCurrentProject.setState({ unlinked: true });
    expect(readOld()).toEqual({ layouts: {}, scope: "none", section: "/agents" });
    useCurrentProject.setState({ id: "p", unlinked: false });
    const state = readOld();
    expect(state).toMatchObject({ scope: "project:p", run: "r1" });
    expect(state.files).toBeUndefined();
  });

  test("the start section wins over the last one, and broken values are passed over", () => {
    localStorage.setItem("devbox.lastSection", "/runs");
    expect(readOld().section).toBe("/runs");
    localStorage.setItem("devbox.startSection", "/source");
    expect(readOld().section).toBe("/source");
    for (const broken of ["{", "null", '{"state":null}', '{"state":{"byProject":[]}}']) {
      localStorage.setItem("devbox.terminalLayout", broken);
      expect(readOld().layouts).toEqual({});
    }
  });
});

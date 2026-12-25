import { agentsSearch } from "../features/agents/AgentsRoute";
import links from "../features/notifications/run-links.json";
import { useCurrentProject } from "../features/projects/store";
import { writeWorkspace } from "../features/projects/workspace";
import { useRunReveal } from "../features/runs/runReveal";
import { bindProjectPanels, isListCollapsed, useLayout } from "../shell/layout";
import { useToasts } from "../ui/Toast";
import { watchInput } from "./input";
import { activePane, LIMITS, targetsIn } from "./layout";
import { applyLink, readLink } from "./links";
import { openFromOutside, openTarget } from "./open";
import { resetWorkbench, useWorkbench } from "./store";
import { parseTarget } from "./target";
import { run } from "./test-kinds";

const shown = () => activePane(useWorkbench.getState().layout);
const all = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root));

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
afterEach(() => {
  document.body.innerHTML = "";
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

test("a run address naming only a project scopes the list, and a task asks the list to show it", () => {
  const scope = { kind: "project", id: "p" };
  expect(readLink("/runs", { projectId: "p" })).toEqual({ section: "/runs", scope });
  const link = readLink("/runs", { projectId: "p", task: "t" })!;
  expect(link).toMatchObject({ section: "/runs", scope });
  expect(useRunReveal.getState().target).toBeUndefined();
  applyLink(link);
  expect(useRunReveal.getState().target).toMatchObject({ owner: { kind: "project", id: "p" }, id: "t" });
  useRunReveal.setState({ target: undefined });
});

// `app` marks what the address bar of this window takes and a notice does not: an owner alone, or a run alone.
test.each(links)("$note: $uri", ({ uri, search, app }) => {
  const query = Object.fromEntries(new URLSearchParams(uri.split("?")[1]));
  const link = readLink("/runs", query);
  if (!search && !app) return expect(link).toBeUndefined();
  if (query.runId) return expect(link).toEqual({ section: "/runs", target: run(query.runId) });
  expect(link).toEqual({
    section: "/runs",
    scope: query.owner ? { kind: "personal" } : { kind: "project", id: query.projectId },
    ...(query.task && { prepare: expect.any(Function) }),
  });
  expect(app === "scope").toBe(!query.task);
});

test.each([
  ["a project", { id: "p", unlinked: false }, { id: undefined, unlinked: true }],
  ["everything", { id: undefined, unlinked: false }, { id: undefined, unlinked: false }],
  ["unlinked work", { id: undefined, unlinked: true }, { id: undefined, unlinked: true }],
])("a personal address in the list of %s asks a list that has the row", (_, before, after) => {
  useCurrentProject.setState(before);
  applyLink(readLink("/runs", { owner: "personal", task: "nightly" })!);
  expect(useCurrentProject.getState()).toMatchObject(after);
  expect(useRunReveal.getState().target).toMatchObject({ owner: { kind: "personal" }, id: "nightly" });
  expect(all()).toEqual([]);
  useRunReveal.setState({ target: undefined });
});

test("a personal address with a run opens it and leaves the scope", () => {
  useCurrentProject.setState({ id: "p", unlinked: false });
  const link = readLink("/runs", { owner: "personal", runId: "r1", task: "nightly" })!;
  expect(link).toEqual({ section: "/runs", target: run("r1") });
  applyLink(link);
  expect(useCurrentProject.getState().id).toBe("p");
  expect(useRunReveal.getState().target).toBeUndefined();
});

test("an address of a moved section gives its target", () => {
  expect(readLink("/runs", { runId: "r1" })).toEqual({ section: "/runs", target: run("r1") });
  expect(readLink("/agents", { id: "a_1-B", view: "list" })).toEqual({
    section: "/agents",
    target: { kind: "agent", id: "a_1-B" },
    place: "preview",
  });
});

test("the grid address of the agents section is the grid's own tab, whatever task it also names", () => {
  const grid = { section: "/agents", target: { kind: "page", name: "agents-grid" } };
  expect(readLink("/agents", { view: "grid" })).toEqual(grid);
  expect(readLink("/agents", { view: "grid", id: "a1" })).toEqual(grid);
});

test("the address of the past conversations opens their tab, as the router and a saved layout give it back", () => {
  const link = { section: "/agents", target: { kind: "page", name: "agents-history" } };
  expect(readLink("/agents", { view: "history" })).toEqual(link);
  expect(readLink("/agents", agentsSearch({ view: "history", id: "a1" }))).toEqual(link);
  expect(parseTarget(JSON.parse(JSON.stringify(link.target)))).toEqual(link.target);
  applyLink(readLink("/agents", { view: "history" })!);
  expect(shown()).toEqual(link.target);
});

test("a source address names a file of a project, or only the project for the list", () => {
  expect(readLink("/source", { root: "project:p" })).toEqual({
    section: "/source",
    scope: { kind: "project", id: "p" },
  });
  const link = readLink("/source", { root: "project:p", path: "src/a.ts", line: 2 })!;
  expect(link).toMatchObject({ section: "/source", target: { kind: "document", root: "project:p", path: "src/a.ts" } });
  expect(link.scope).toBeUndefined();
  for (const search of [
    {},
    { root: "vault" },
    { root: "project:p", path: "../x" },
    { root: "project:p", path: null },
    { path: "a.ts" },
  ])
    expect(readLink("/source", search), JSON.stringify(search)).toBeUndefined();
});

test("anything else gives nothing: an unknown address, no target, or a value today's parsers refuse", () => {
  for (const [path, search] of [
    ["/notes", { runId: "r1" }],
    ["/runs", {}],
    ["/runs", { runId: "  " }],
    ["/runs", { runId: 7 }],
    ["/runs", { runId: "r".repeat(257) }],
    ["/runs", { runId: ["r1"] }],
    ["/runs", { runId: "r1", owner: "x" }],
    ["/runs", { runId: "r1", owner: "" }],
    ["/runs", { runId: "r1", owner: "personal", projectId: "p" }],
    ["/runs", { task: "t" }],
    ["/runs", { task: "t", owner: "x" }],
    ["/runs", { task: "t", owner: "personal", projectId: "p" }],
    ["/runs", { task: "t".repeat(257), owner: "personal" }],
    ["/runs", { runId: "r".repeat(257), owner: "personal" }],
    ["/agents", {}],
    ["/agents", { id: "" }],
    ["/agents", { id: "../x" }],
    ["/agents", { id: "a".repeat(129) }],
    ["/agents", { view: "list" }],
  ] as const)
    expect(readLink(path, search), JSON.stringify([path, search])).toBeUndefined();
});

test("applying a link prepares the screen first, then shows scope and target", () => {
  const prepare = vi.fn(() => expect(all()).toEqual([]));
  expect(applyLink({ prepare, target: run("r1"), scope: { kind: "project", id: "p" } })).toBe(true);
  expect(prepare).toHaveBeenCalledOnce();
  expect(shown()).toEqual(run("r1"));
  expect(useCurrentProject.getState().id).toBe("p");
  expect(applyLink({ scope: { kind: "unlinked" } })).toBe(true);
  expect(useCurrentProject.getState()).toMatchObject({ id: undefined, unlinked: true });
});

test("a task asked for from outside takes a tab of its own, a pressed one the preview tab", () => {
  openTarget(run("looked"), { place: "preview" });
  openTarget(run("seen"));
  applyLink(readLink("/agents", { id: "a1" })!, { outside: true });
  expect(all()).toEqual([run("looked"), run("seen"), { kind: "agent", id: "a1" }]);
  applyLink(readLink("/agents", { id: "a2" })!);
  expect(all()).toEqual([{ kind: "agent", id: "a2" }, run("seen"), { kind: "agent", id: "a1" }]);
});

test.each(["dialog", "composition"])("a target nobody asked for stays behind during a %s", (kind) => {
  const stop = watchInput(window);
  openTarget(run("seen"));
  const field = document.body.appendChild(document.createElement("textarea"));
  field.focus();
  if (kind === "dialog") document.body.appendChild(document.createElement("div")).setAttribute("role", "dialog");
  else field.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
  const focus = useWorkbench.getState().focus;

  expect(openFromOutside(run("later"))).toBe(false);
  expect(applyLink({ target: run("linked"), scope: { kind: "unlinked" } }, { outside: true })).toBe(false);

  expect(all()).toEqual([run("seen"), run("later"), run("linked")]);
  expect(shown()).toEqual(run("seen"));
  expect(useWorkbench.getState().focus).toBe(focus);
  expect(useCurrentProject.getState().unlinked).toBe(false);
  expect(document.activeElement).toBe(field);
  stop();
});

test("a target from outside is shown when nothing is in the way, and a refusal answers false", () => {
  expect(openFromOutside(run("r1"))).toBe(true);
  expect(shown()).toEqual(run("r1"));
  for (let index = 1; index < LIMITS.tabs; index += 1) openTarget(run(`t${index}`));
  expect(openFromOutside(run("over"))).toBe(false);
});

test("a refused link changes nothing, nor does one behind a dialog whose pane is on screen", () => {
  const prepare = vi.fn();
  openTarget(run("seen"));
  const dialog = document.body.appendChild(document.createElement("div"));
  dialog.setAttribute("role", "dialog");
  expect(applyLink({ prepare, target: run("seen") }, { outside: true })).toBe(false);
  expect(prepare).not.toHaveBeenCalled();
  dialog.remove();
  for (let index = 1; index < LIMITS.tabs; index += 1) openTarget(run(`t${index}`));
  expect(applyLink({ prepare, target: run("over"), scope: { kind: "project", id: "p" } })).toBe(false);
  expect(prepare).not.toHaveBeenCalled();
  expect(useCurrentProject.getState().id).toBeUndefined();
  expect(useToasts.getState().items).toHaveLength(1);
});

test("opening a target folds only a list that showList unfolded on a narrow window", () => {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1000 });
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: true, listShown: false });
  useLayout.getState().showList();
  openTarget(run("quiet"), { show: "behind" });
  openTarget(run("pressed"), { place: "preview", show: "visible" });
  openFromOutside(run("told"));
  expect(useLayout.getState().listAutoCollapsed).toBe(false);
  openTarget(run("r1"));
  expect(useLayout.getState()).toMatchObject({ listAutoCollapsed: true, listShown: false });
  // Nothing to fold: nothing is written.
  const written = vi.spyOn(Storage.prototype, "setItem");
  useLayout.getState().settleList();
  expect(written).not.toHaveBeenCalled();
  // [목록 펼치기]: the user's own opening is left alone.
  useLayout.getState().toggleList();
  openTarget(run("r2"));
  expect(useLayout.getState()).toMatchObject({ listCollapsed: false, listAutoCollapsed: false });
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1024 });
});

test("the list the user folded stays folded: a link with a target never unfolds it", () => {
  useLayout.setState({ listCollapsed: true, listAutoCollapsed: false, listShown: false });
  expect(applyLink({ section: "/agents", target: run("r1") }, { outside: true })).toBe(true);
  expect(applyLink({ section: "/agents", target: run("r2") })).toBe(true);
  expect(useLayout.getState().listCollapsed).toBe(true);
});

test("folding again brings back the choice that showList set aside", () => {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1000 });
  useLayout.setState({ listCollapsed: true, listAutoCollapsed: true, listShown: false });
  useLayout.getState().showList();
  openTarget(run("r1"));
  expect(useLayout.getState()).toMatchObject({ listCollapsed: true, listAutoCollapsed: true });
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1024 });
});

// The other project's saved panels come in with the switch: the list the link asked for must still show.
test.each([1280, 1000])("a link with only a scope shows the list over that project's saved fold (%s px)", (width) => {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: width < 1100, listShown: false });
  writeWorkspace("p", "panels", { listCollapsed: true });
  const unbind = bindProjectPanels();
  applyLink({ section: "/runs", scope: { kind: "project", id: "p" } });
  expect(isListCollapsed(useLayout.getState())).toBe(false);
  unbind();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1024 });
});

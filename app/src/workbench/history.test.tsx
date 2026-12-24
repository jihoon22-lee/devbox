import { createBrowserHistory, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import { useCurrentProject } from "../features/projects/store";
import { useLayout } from "../shell/layout";
import { buildRouter } from "../shell/router";
import { TooltipProvider } from "../ui";
import { Area } from "./Area";
import { goSection } from "./history";
import { activateTab, activePane, emptyLayout, focusPane, type Layout, openPane, targetsIn } from "./layout";
import { applyLink } from "./links";
import { moveTo, splitPane } from "./menus";
import { MOVED } from "./moved";
import { closeTargets, openTarget } from "./open";
import { changeLayout, resetWorkbench, useWorkbench } from "./store";
import { fakeKinds, run, section, Wired } from "./test-kinds";

const moved = MOVED as Set<string>;
const layout = () => useWorkbench.getState().layout;
const shown = () => activePane(layout());
const count = () => layout().tabs.flatMap((tab) => targetsIn(tab.root)).length;
const path = () => window.location.pathname;
const length = () => window.history.length;
/** Each user action is an event of its own, so the browser history does not merge them. */
const user = (action: () => unknown) => act(async () => void action());
const go = async (step: -1 | 1, expected: () => void) => {
  act(() => window.history.go(step));
  await waitFor(expected);
};

let view: ReturnType<typeof render>;
const Body = () => (
  <Wired>
    <TooltipProvider>
      <Area kinds={fakeKinds} />
    </TooltipProvider>
  </Wired>
);
/** A main window that starts on the runs section, with the layout as it is. */
async function start() {
  window.history.replaceState({}, "", "/runs");
  const router = buildRouter(
    {
      frame: () => <Body />,
      pages: {},
      settings: () => null,
      popouts: [],
    },
    createBrowserHistory(),
  );
  view = render(<RouterProvider router={router} />);
  await waitFor(() => expect(router.state.location.pathname).toBe("/runs"));
  await screen.findByRole("tablist");
  return router;
}
beforeEach(async () => {
  resetWorkbench();
  localStorage.clear();
  moved.add("/runs").add("/agents");
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  await start();
});
afterEach(() => {
  view.unmount();
  moved.clear();
  window.history.replaceState({}, "", "/");
});

// First in the file: the routers of earlier tests stay on the browser history and would write the entry too.
test("the pane of the entry the window starts on is kept in that entry, so Back finds it after a reload", async () => {
  view.unmount();
  // Laid out without the store's actions: the router of this file's `start` would still record them.
  const opened = openPane(emptyLayout(), run("a"), { place: "tab", show: true }) as Layout;
  resetWorkbench(openPane(opened, run("b"), { place: "tab", show: false }) as Layout);
  const entries = length();
  await start();
  expect(length()).toBe(entries);
  expect(window.history.state.pane).toBe("run:a");
  await user(() => changeLayout((layout) => activateTab(layout, layout.tabs[1]!.id)));
  expect(window.history.state.pane).toBe("run:b");
  // A reload: what only the old window remembered is gone, the entries and the layout stay.
  view.unmount();
  const saved = layout();
  resetWorkbench(saved);
  const router = buildRouter(
    { frame: () => <Body />, pages: {}, settings: () => null, popouts: [] },
    createBrowserHistory(),
  );
  view = render(<RouterProvider router={router} />);
  await screen.findByRole("tablist");
  await go(-1, () => expect(shown()).toEqual(run("a")));
});

test("back and forward show the list and the pane of that entry, and never reopen a closed one", async () => {
  await user(() => openTarget(run("a")));
  await user(() => goSection("/agents"));
  await user(() => openTarget(run("b")));
  await go(-1, () => expect(shown()).toEqual(run("a")));
  expect(path()).toBe("/agents");
  await go(-1, () => expect(path()).toBe("/runs"));
  expect(shown()).toEqual(run("a"));
  expect(section("run:a")).toHaveFocus();

  await user(() => closeTargets(["run:b"]));
  await go(1, () => expect(path()).toBe("/agents"));
  // The entry whose pane was closed: only its list, which is the same here.
  await go(1, () => expect(window.history.state.pane).toBe("run:b"));
  expect(shown()).toEqual(run("a"));
  expect(count()).toBe(1);
});

test("goSection and openTarget of one event make one entry, and back leaves it", async () => {
  await user(() => openTarget(run("a")));
  const before = length();
  await user(() => {
    goSection("/agents");
    openTarget(run("b"));
  });
  expect(length()).toBe(before + 1);
  expect(path()).toBe("/agents");
  await go(-1, () => expect(path()).toBe("/runs"));
  expect(shown()).toEqual(run("a"));
});

test("a tab switch adds an entry; going through the recent tabs adds it once, when it is settled", async () => {
  await user(() => openTarget(run("a")));
  await user(() => openTarget(run("b")));
  await user(() => openTarget(run("c")));
  const [a, b] = layout().tabs;
  // A pane that leaves with the focus hands it on, which settles the tab it goes to.
  act(() => (document.activeElement as HTMLElement).blur());
  const before = length();
  await user(() => changeLayout((now) => activateTab(now, b!.id, true)));
  await user(() => changeLayout((now) => activateTab(now, a!.id, true)));
  expect(length()).toBe(before);
  await user(() => changeLayout((now) => activateTab(now, a!.id)));
  expect(length()).toBe(before + 1);
  await go(-1, () => expect(shown()).toEqual(run("c")));
});

test("focus within a tab changes what the entry remembers; open behind, close and move add nothing", async () => {
  await user(() => openTarget(run("a")));
  await user(() => openTarget(run("b"), { place: "right" }));
  const before = length();
  await user(() => changeLayout((now) => focusPane(now, "run:a")));
  await user(() => openTarget(run("quiet"), { show: "behind" }));
  await user(() => openTarget(run("a")));
  expect(length()).toBe(before);
  await user(() => openTarget(run("c")));
  await user(() => closeTargets(["run:quiet"]));
  await user(() => moveTo({ pane: "run:b" }, { index: 0 }));
  expect(length()).toBe(before + 1);
  // The entry of before remembers the pane the focus went to last, not the one that was opened.
  await go(-1, () => expect(shown()).toEqual(run("a")));
});

test("opening from a section without the body goes to the target's section; a tab behind stays put", async () => {
  await user(() => goSection("/notes"));
  await waitFor(() => expect(path()).toBe("/notes"));
  await user(() => openTarget(run("quiet"), { show: "behind" }));
  expect(path()).toBe("/notes");
  const before = length();
  await user(() => openTarget(run("a")));
  expect(path()).toBe("/runs");
  expect(length()).toBe(before + 1);
  expect(shown()).toEqual(run("a"));
});

test("a split from a menu adds one entry, and back returns to where the user was", async () => {
  await user(() => openTarget(run("a")));
  await user(() => openTarget(run("b"), { place: "right" }));
  await user(() => openTarget(run("c")));
  act(() => (document.activeElement as HTMLElement).blur());
  let before = length();
  // A tab that is not shown.
  await user(() => splitPane("run:a", "right", fakeKinds));
  expect(length()).toBe(before + 1);
  await go(-1, () => expect(shown()).toEqual(run("c")));
  // Another pane of the shown tab.
  await user(() => changeLayout((now) => focusPane(now, "run:b")));
  before = length();
  await user(() => splitPane("run:a", "down", fakeKinds));
  expect(length()).toBe(before + 1);
  await go(-1, () => expect(shown()).toEqual(run("b")));
});

test("back reaches the tab the window started with, also after a move that names no pane", async () => {
  view.unmount();
  resetWorkbench();
  for (const id of ["b", "a"])
    changeLayout((now) => openPane(now, run(id), { place: "tab", show: true }) as typeof now);
  const router = await start();
  const other = () => layout().tabs.find((tab) => tab.id !== layout().active)!.id;
  // The way a command still moves: nothing of the body in the call.
  await user(() => router.navigate({ to: "/agents" }));
  await user(() => changeLayout((now) => activateTab(now, other())));
  expect(shown()).toEqual(run("b"));
  await go(-1, () => expect(shown()).toEqual(run("a")));
});

test("the section and pane that are shown add no entry: the one the window started on, and one goSection made", async () => {
  view.unmount();
  resetWorkbench();
  changeLayout((now) => openPane(now, run("a"), { place: "tab", show: true }) as typeof now);
  await start();
  // `history.length` cannot tell: a push from the middle of the stack cuts the entries ahead off.
  const entry = () => window.history.state.__TSR_key;
  let before = entry();
  await user(() => goSection("/runs"));
  expect(entry()).toBe(before);
  await user(() => goSection("/agents"));
  before = entry();
  await user(() => goSection("/agents"));
  expect(entry()).toBe(before);
  await go(-1, () => expect(path()).toBe("/runs"));
});

test("a link with only a scope to the section already shown adds no entry and shows the list", async () => {
  view.unmount();
  const router = await start();
  // As while an address that names a project is being opened: it still holds its search.
  await user(() => router.history.replace("/runs?projectId=p"));
  useLayout.setState({ listCollapsed: true });
  const before = window.history.state.__TSR_key;
  await user(() => applyLink({ section: "/runs", scope: { kind: "unlinked" } }));
  expect(window.history.state.__TSR_key).toBe(before);
  expect(useLayout.getState().listCollapsed).toBe(false);
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

test("starting on an address that only names a source root adds no entry, cleans it, and back keeps the scope", async () => {
  view.unmount();
  moved.add("/source");
  window.history.replaceState({}, "", "/source?root=project%3Ap");
  const entries = length();
  const router = buildRouter(
    { frame: () => <Body />, pages: {}, settings: () => null, popouts: [] },
    createBrowserHistory(),
  );
  view = render(<RouterProvider router={router} />);
  await waitFor(() => expect(useCurrentProject.getState().id).toBe("p"));
  expect(length()).toBe(entries);
  expect(window.location.search).not.toContain("root=");
  await user(() => goSection("/agents"));
  act(() => useCurrentProject.getState().set("q"));
  await go(-1, () => expect(path()).toBe("/source"));
  expect(useCurrentProject.getState().id).toBe("q");
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

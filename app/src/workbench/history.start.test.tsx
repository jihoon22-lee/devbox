/**
 * A file of its own: the routers of earlier tests stay on the browser history and would write the pane into the
 * entry themselves.
 */
import { createBrowserHistory, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import { buildRouter } from "../shell/router";
import { TooltipProvider } from "../ui";
import { Area } from "./Area";
import { activateTab, activePane, emptyLayout, type Layout, openPane } from "./layout";
import { MOVED } from "./moved";
import { changeLayout, resetWorkbench, useWorkbench } from "./store";
import { fakeKinds, run, Wired } from "./test-kinds";

const moved = MOVED as Set<string>;
const layout = () => useWorkbench.getState().layout;

/** A main window on the runs section, with the layout as it is. */
function start() {
  const router = buildRouter(
    {
      frame: () => (
        <Wired>
          <TooltipProvider>
            <Area kinds={fakeKinds} />
          </TooltipProvider>
        </Wired>
      ),
      pages: {},
      settings: () => null,
      popouts: [],
    },
    createBrowserHistory(),
  );
  return render(<RouterProvider router={router} />);
}
afterEach(() => {
  moved.clear();
  window.history.replaceState({}, "", "/");
});

test("the pane of the entry the window starts on is kept in that entry, so Back finds it after a reload", async () => {
  localStorage.clear();
  moved.add("/runs");
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  const opened = openPane(emptyLayout(), run("a"), { place: "tab", show: true }) as Layout;
  resetWorkbench(openPane(opened, run("b"), { place: "tab", show: false }) as Layout);
  window.history.replaceState({}, "", "/runs");
  const entries = window.history.length;
  const view = start();
  await screen.findByRole("tablist");
  await waitFor(() => expect(window.history.state.pane).toBe("run:a"));
  expect(window.history.length).toBe(entries);
  await act(async () => void changeLayout((layout) => activateTab(layout, layout.tabs[1]!.id)));
  expect(window.history.state.pane).toBe("run:b");
  // A reload: what only the old window remembered is gone, the entries and the layout stay.
  view.unmount();
  resetWorkbench(layout());
  const again = start();
  await screen.findByRole("tablist");
  act(() => window.history.go(-1));
  await waitFor(() => expect(activePane(layout())).toEqual(run("a")));
  again.unmount();
});

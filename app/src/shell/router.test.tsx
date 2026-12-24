import {
  createBrowserHistory,
  createMemoryHistory,
  Outlet,
  type RouterHistory,
  RouterProvider,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { useSettingsUi } from "../features/settings/open";
import { activePane } from "../workbench/layout";
import * as workbench from "../workbench/open";
import { resetWorkbench, useWorkbench } from "../workbench/store";
import { moveSections } from "../workbench/test-moved";
import { buildRouter, lastSection, protectPopoutHistory } from "./router";

test("popout history blocks main sections and other kinds but retains note navigation and code renames", async () => {
  for (const path of ["/popout/note/a.md", "/popout/code/a", "/popout/agent/a", "/popout/terminal/a"]) {
    const history = createMemoryHistory({ initialEntries: [path] });
    const release = protectPopoutHistory(history);
    for (const next of ["/settings", "/tools", "/popout/agents-grid", "/popout/code/", "/popout/agent/new"]) {
      history.push(next);
      await Promise.resolve();
      expect(history.location.pathname).toBe(path);
    }
    history.replace(`${path}2`);
    await Promise.resolve();
    expect(history.location.pathname).toBe(/\/(note|code)\//.test(path) ? `${path}2` : path);
    release();
  }
});

test("last section is allowlisted with storage failure fallback", () => {
  localStorage.setItem("devbox.lastSection", "/notes");
  expect(lastSection()).toBe("/notes");
  // What 1.0.5 kept for its settings screen, which is a pane now.
  localStorage.setItem("devbox.lastSection", "/settings");
  expect(lastSection()).toBe("/agents");
  localStorage.setItem("devbox.lastSection", "https://evil.test");
  expect(lastSection()).toBe("/agents");
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw Error();
  });
  expect(lastSection()).toBe("/agents");
});
test("index leads a 1.0.5 settings address kept as the last section to a section and preserves gateway and DOM renderer", async () => {
  resetWorkbench();
  localStorage.setItem("devbox.lastSection", "/settings");
  const router = buildRouter(
    () => <Outlet />,
    createMemoryHistory({ initialEntries: ["/?gateway=ws%3A%2F%2Flocalhost%3A1451%2F%3Ftoken%3Downed&renderer=dom"] }),
  );
  render(<RouterProvider router={router} />);
  await screen.findByText("에이전트");
  expect(router.state.location.pathname).toBe("/agents");
  await act(async () => router.navigate({ to: "/notes" }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/notes"));
  expect(router.state.location.search).toEqual({ gateway: "ws://localhost:1451/?token=owned", renderer: "dom" });
  expect(localStorage.getItem("devbox.lastSection")).toBe("/notes");
});
test.each([
  ["/settings?tab=activity&gateway=g&renderer=dom", "settings"],
  ["/search?gateway=g&renderer=dom", "search"],
] as const)("%s opens its pane beside the last section, once for each navigation", async (address, name) => {
  resetWorkbench();
  useSettingsUi.setState({ tab: "general" });
  localStorage.setItem("devbox.lastSection", "/notes");
  const opened = () => activePane(useWorkbench.getState().layout);
  const tabs = () => useWorkbench.getState().layout.tabs.length;
  const shown = () => `${window.location.pathname}${window.location.search}`;
  const start = () => {
    const router = buildRouter(() => <Outlet />, createBrowserHistory());
    const view = render(
      <StrictMode>
        <RouterProvider router={router} />
      </StrictMode>,
    );
    return { router, view };
  };
  window.history.replaceState({}, "", address);
  const first = start();
  await waitFor(() => expect(shown()).toBe("/notes?gateway=g&renderer=dom"));
  expect(opened()).toEqual({ kind: "page", name });
  if (name === "settings") expect(useSettingsUi.getState().tab).toBe("activity");
  await act(async () => void workbench.openTarget({ kind: "run", id: "r1" }));
  await act(async () => first.router.history.push(address));
  await waitFor(() => expect(shown()).toBe("/notes?gateway=g&renderer=dom"));
  expect(opened()).toEqual({ kind: "page", name });
  expect(tabs()).toBe(2);
  act(() => first.router.history.back());
  await waitFor(() => expect(opened()).toEqual({ kind: "run", id: "r1" }));
  first.view.unmount();
  // The address left behind names nothing, so a second start opens nothing again.
  resetWorkbench();
  const second = start();
  await waitFor(() => expect(second.router.state.status).toBe("idle"));
  expect(shown()).toBe("/notes?gateway=g&renderer=dom");
  expect(tabs()).toBe(0);
  second.view.unmount();
  window.history.replaceState({}, "", "/");
});
test("the address of a pane keeps the list that is shown while storage is blocked", async () => {
  resetWorkbench();
  for (const method of ["getItem", "setItem"] as const)
    vi.spyOn(Storage.prototype, method).mockImplementation(() => {
      throw Error("blocked");
    });
  const router = buildRouter(() => <Outlet />, createMemoryHistory({ initialEntries: ["/notes"] }));
  render(<RouterProvider router={router} />);
  await waitFor(() => expect(router.state.status).toBe("idle"));
  await act(async () => router.history.push("/settings"));
  await waitFor(() => expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "page", name: "settings" }));
  expect(router.history.location.pathname).toBe("/notes");
  // A pane left in the layout would add an entry in the router tests below.
  resetWorkbench();
});
test("unknown routes provide a usable recovery link despite unavailable storage", async () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw Error("storage unavailable");
  });
  const router = buildRouter(() => <Outlet />, createMemoryHistory({ initialEntries: ["/missing"] }));
  render(<RouterProvider router={router} />);
  const link = await screen.findByRole("link", { name: "에이전트로 이동" });
  fireEvent.click(link);
  await screen.findByText("에이전트");
});

beforeEach(() => vi.spyOn(window, "scrollTo").mockImplementation(() => {}));

test("injected section pages validate search and popouts bypass the frame without changing last section", async () => {
  localStorage.setItem("devbox.lastSection", "/notes");
  const router = buildRouter(
    {
      frame: () => (
        <div data-testid="shell-frame">
          <Outlet />
        </div>
      ),
      pages: {
        "/terminal": {
          component: () => <p>터미널 페이지</p>,
          validateSearch: (search) => ({ selected: typeof search.selected === "string" ? search.selected : undefined }),
        },
      },
      popouts: [{ path: "/popout/terminal/$id", component: () => <p>분리 터미널</p> }],
    },
    createMemoryHistory({ initialEntries: ["/popout/terminal/owned?gateway=ws%3A%2F%2Flocalhost%3A1451"] }),
  );
  render(<RouterProvider router={router} />);
  await screen.findByText("분리 터미널");
  expect(screen.queryByTestId("shell-frame")).toBeNull();
  expect(localStorage.getItem("devbox.lastSection")).toBe("/notes");
  await act(async () => router.navigate({ to: "/terminal", search: { selected: "owned" } }));
  await screen.findByText("터미널 페이지");
  expect(screen.getByTestId("shell-frame")).toBeInTheDocument();
  expect(router.state.location.search).toEqual({ gateway: "ws://localhost:1451", selected: "owned" });
  expect(localStorage.getItem("devbox.lastSection")).toBe("/terminal");
});

test("chosen start section changes only the index redirect and preserves explicit routes", async () => {
  localStorage.setItem("devbox.startSection", "/terminal");
  localStorage.setItem("devbox.lastSection", "/notes");
  const router = buildRouter(() => <Outlet />, createMemoryHistory({ initialEntries: ["/?renderer=dom"] }));
  const view = render(<RouterProvider router={router} />);
  await waitFor(() => expect(router.state.location.pathname).toBe("/terminal"));
  expect(router.state.location.search).toEqual({ renderer: "dom" });
  view.unmount();
  const explicit = buildRouter(() => <Outlet />, createMemoryHistory({ initialEntries: ["/notes"] }));
  render(<RouterProvider router={explicit} />);
  await waitFor(() => expect(explicit.state.location.pathname).toBe("/notes"));
  localStorage.removeItem("devbox.startSection");
});

// What history.ts relies on in the installed router-core 1.171.35 and history 1.162.5.
describe("the installed router and history", () => {
  const main = (history: RouterHistory) => buildRouter(() => <Outlet />, history);
  function watch(router: ReturnType<typeof main>) {
    const seen: string[] = [];
    router.subscribe("onBeforeNavigate", ({ toLocation }) => seen.push(toLocation.href));
    return seen;
  }

  test("onBeforeNavigate fires once, in place, at the start, on a move, on the same address and on back and forward", async () => {
    window.history.replaceState({}, "", "/notes");
    const router = main(createBrowserHistory());
    const seen = watch(router);
    const view = render(
      <StrictMode>
        <RouterProvider router={router} />
      </StrictMode>,
    );
    await waitFor(() => expect(seen).toEqual(["/notes"]));
    act(() => {
      void router.navigate({ to: "/runs" });
      expect(seen).toEqual(["/notes", "/runs"]);
    });
    await act(() => router.navigate({ to: "/runs" }));
    expect(seen).toEqual(["/notes", "/runs", "/runs"]);
    act(() => router.history.back());
    await waitFor(() => expect(seen).toHaveLength(4));
    expect(seen[3]).toBe("/notes");
    act(() => router.history.forward());
    await waitFor(() => expect(seen).toHaveLength(5));
    expect(seen[4]).toBe("/runs");
    view.unmount();
    window.history.replaceState({}, "", "/");
  });

  test("a browser history merges a push and a replace of one microtask; another state makes another entry", async () => {
    window.history.replaceState({}, "", "/notes");
    const router = main(createBrowserHistory());
    const view = render(<RouterProvider router={router} />);
    await waitFor(() => expect(router.state.location.pathname).toBe("/notes"));
    let length = window.history.length;
    await act(async () => {
      router.history.push("/runs", { pane: "a" });
      router.history.push("/agents", { pane: "b" });
      router.history.replace("/agents", { pane: "c" });
    });
    expect(window.history.length).toBe(length + 1);
    expect(window.history.state.pane).toBe("c");
    length = window.history.length;
    await act(() => router.navigate({ to: "/agents", state: { pane: "d" } }));
    expect(window.history.length).toBe(length + 1);
    view.unmount();
    window.history.replaceState({}, "", "/");
  });
});

test("an address that names a target opens it once for each navigation and keeps only gateway and renderer", async () => {
  const restore = moveSections("/runs");
  const opened = vi.spyOn(workbench, "openTarget");
  window.history.replaceState({}, "", "/runs?runId=r1&gateway=g&renderer=dom&extra=1");
  const router = buildRouter(() => <Outlet />, createBrowserHistory());
  const length = window.history.length;
  const view = render(
    <StrictMode>
      <RouterProvider router={router} />
    </StrictMode>,
  );
  const address = () => `${window.location.pathname}${window.location.search}`;
  await waitFor(() => expect(address()).toBe("/runs?gateway=g&renderer=dom"));
  expect(opened.mock.calls).toEqual([[{ kind: "run", id: "r1" }]]);
  expect(window.history.length).toBe(length);
  await act(() => router.navigate({ to: "/runs", search: { runId: "r1" } }));
  await waitFor(() => expect(address()).toBe("/runs?gateway=g&renderer=dom"));
  expect(opened).toHaveBeenCalledTimes(2);
  view.unmount();
  restore();
  resetWorkbench();
  window.history.replaceState({}, "", "/");
});

import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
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
  localStorage.setItem("devbox.lastSection", "/settings");
  expect(lastSection()).toBe("/settings");
  localStorage.setItem("devbox.lastSection", "https://evil.test");
  expect(lastSection()).toBe("/agents");
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
    throw Error();
  });
  expect(lastSection()).toBe("/agents");
});
test("index restores settings and preserves gateway and DOM renderer across navigation", async () => {
  localStorage.setItem("devbox.lastSection", "/settings");
  const router = buildRouter(
    () => <Outlet />,
    () => <p>설정 페이지</p>,
    createMemoryHistory({ initialEntries: ["/?gateway=ws%3A%2F%2Flocalhost%3A1451%2F%3Ftoken%3Downed&renderer=dom"] }),
  );
  render(<RouterProvider router={router} />);
  await screen.findByText("설정 페이지");
  await act(async () => router.navigate({ to: "/notes" }));
  await waitFor(() => expect(router.state.location.pathname).toBe("/notes"));
  expect(router.state.location.search).toEqual({ gateway: "ws://localhost:1451/?token=owned", renderer: "dom" });
  expect(localStorage.getItem("devbox.lastSection")).toBe("/notes");
});
test("unknown routes provide a usable recovery link despite unavailable storage", async () => {
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw Error("storage unavailable");
  });
  const router = buildRouter(
    () => <Outlet />,
    () => <p>설정 페이지</p>,
    createMemoryHistory({ initialEntries: ["/missing"] }),
  );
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
      settings: () => <p>설정 페이지</p>,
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
  const router = buildRouter(
    () => <Outlet />,
    () => <p>설정 페이지</p>,
    createMemoryHistory({ initialEntries: ["/?renderer=dom"] }),
  );
  const view = render(<RouterProvider router={router} />);
  await waitFor(() => expect(router.state.location.pathname).toBe("/terminal"));
  expect(router.state.location.search).toEqual({ renderer: "dom" });
  view.unmount();
  const explicit = buildRouter(
    () => <Outlet />,
    () => <p>설정 페이지</p>,
    createMemoryHistory({ initialEntries: ["/notes"] }),
  );
  render(<RouterProvider router={explicit} />);
  await waitFor(() => expect(explicit.state.location.pathname).toBe("/notes"));
  localStorage.removeItem("devbox.startSection");
});

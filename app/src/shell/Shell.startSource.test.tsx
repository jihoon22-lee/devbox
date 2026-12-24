import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useCurrentProject } from "../features/projects/store";
import { ProjectWire } from "../features/projects/test-wire";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { openTarget } from "../workbench/open";
import { resetWorkbench } from "../workbench/store";
import { useLayout } from "./layout";
import { Shell } from "./Shell";
import { activeSource } from "./startSource";

vi.mock("../features/terminal/TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => <button type="button">view {id}</button>,
}));

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
test("the bottom shell is the active pane while it was focused last; other panels and screens offer none", async () => {
  window.history.replaceState({}, "", "/terminal");
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  localStorage.setItem("devbox.bottomTerminal.project:p", "under");
  useCurrentProject.setState({ id: "p" });
  useLayout.setState({ bottomOpen: true, bottomTab: "terminal" });
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  // The window reads the saved layout when it starts, so the pane is opened after that.
  await act(async () => void openTarget({ kind: "terminal", id: "main" }));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  const session = (id: string) => ({
    id,
    projectId: "p",
    title: id,
    cwd: "/fixture",
    command: "bash",
    kind: "shell" as const,
    alive: true,
    createdMs: 1,
  });
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("main"), session("under")] }));
  const under = await screen.findByText("view under");
  expect(activeSource()).toEqual({ kind: "terminal", id: "main" });
  act(() => under.focus());
  expect(activeSource()).toEqual({ kind: "terminal", id: "under" });
  // Plain page text takes the focus to the page, not past it to the unmarked <main>.
  await userEvent.click(document.querySelector("[data-workbench]") as HTMLElement);
  expect(activeSource()).toEqual({ kind: "terminal", id: "main" });
  act(() => under.focus());
  act(() => screen.getByRole("button", { name: "알림 0개" }).focus());
  expect(activeSource()).toEqual({ kind: "terminal", id: "under" });
  fireEvent.click(screen.getByRole("button", { name: "하단 패널 접기" }));
  expect(activeSource()).toEqual({ kind: "terminal", id: "main" });
  act(() => useLayout.setState({ bottomOpen: true, bottomTab: "logs" }));
  act(() => screen.getByRole("tab", { name: "로그" }).focus());
  expect(activeSource()).toEqual({ kind: "terminal", id: "main" });
  // Agents change the list only: the shell's pane stays where it was.
  fireEvent.click(screen.getByRole("button", { name: "에이전트" }));
  await waitFor(() => expect(window.location.pathname).toBe("/agents"));
  expect(activeSource()).toEqual({ kind: "terminal", id: "main" });
  fireEvent.click(screen.getByRole("button", { name: "설정" }));
  await waitFor(() => expect(window.location.pathname.startsWith("/settings")).toBe(true));
  await waitFor(() => expect(activeSource()).toBeUndefined());
  act(() => screen.getByRole("tab", { name: "문제" }).click());
  expect(activeSource()).toBeUndefined();
  view.unmount();
  localStorage.clear();
  window.history.replaceState({}, "", "/");
});

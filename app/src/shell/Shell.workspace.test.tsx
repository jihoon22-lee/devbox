import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useCurrentProject } from "../features/projects/store";
import { readWorkspace, setWorkspaceEnabled, writeWorkspace } from "../features/projects/workspace";
import { RunWire, runFixture } from "../features/runs/test-wire";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { useLayout } from "./layout";
import { Shell } from "./Shell";

beforeEach(() => {
  vi.stubGlobal("name", "popout-agent-owned");
  vi.stubGlobal("innerWidth", 1280);
  vi.stubGlobal("innerHeight", 900);
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  localStorage.clear();
  setWorkspaceEnabled(true);
  useCurrentProject.getState().set("p");
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: false, bottomOpen: false });
});
afterEach(() => {
  cleanup();
  useCurrentProject.getState().set(undefined);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.history.replaceState({}, "", "/");
});
function mountShell(path: string) {
  window.history.replaceState({}, "", path);
  const wire = new RunWire();
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  return wire;
}
test("a popout reaching a normal route cannot restore or overwrite the main run", async () => {
  writeWorkspace("p", "run", { runId: "saved" });
  const wire = mountShell("/runs?renderer=dom");
  await screen.findByText("PID 111");
  expect(wire.requests("runtime.get").map((row) => row.params)).toEqual([{ runId: runFixture.id }]);
  fireEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  await waitFor(() => expect(screen.getByText("PID 111")).toBeVisible());
  expect(readWorkspace("p", "run")).toEqual({ runId: "saved" });
});
test("a popout cannot change the main workspace preference, including after navigation", async () => {
  const wire = mountShell("/settings?tab=general&renderer=dom");
  await screen.findByRole("region", { name: "일반 설정" });
  expect(screen.queryByRole("checkbox", { name: "프로젝트별 작업 환경 기억" })).not.toBeInTheDocument();
  writeWorkspace("p", "run", { runId: "saved" });
  await act(async () => {
    fireEvent.keyDown(window, { code: "Digit3", ctrlKey: true });
  });
  await screen.findByText("PID 111");
  fireEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  expect(wire.requests("runtime.get").map((row) => row.params)).toEqual([{ runId: runFixture.id }]);
  expect(readWorkspace("p", "run")).toEqual({ runId: "saved" });
});
test("the main shell retains control of project restoration", async () => {
  vi.stubGlobal("name", "main");
  mountShell("/settings?tab=general&renderer=dom");
  expect(await screen.findByRole("checkbox", { name: "프로젝트별 작업 환경 기억" })).toBeChecked();
  fireEvent.keyDown(window, { code: "Digit3", ctrlKey: true });
  await screen.findByText("PID 111");
  fireEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  expect(readWorkspace("p", "run")).toEqual({ runId: runFixture.id });
});

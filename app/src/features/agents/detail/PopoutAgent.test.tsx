import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { buildRouter } from "../../../shell/router";
import { TooltipProvider } from "../../../ui";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { AgentDataProvider } from "../AgentData";
import { task } from "../test-fixtures";
import { AutoWire, shell } from "../test-panes";
import { PopoutAgent } from "./AgentDetail";

const terminal = vi.hoisted(() => {
  let release!: () => void;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release };
});
vi.mock("../../terminal/TerminalView", async () => {
  await terminal.ready;
  return import("./test-terminal");
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("a popout keeps a late terminal from taking focus after typing and blurring", async () => {
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  // Only the main window's frame watches input for us.
  const router = buildRouter(
    {
      popoutLabel: "popout-agent-waiting",
      frame: () => null,
      pages: {},
      popouts: [{ path: "/popout/agent/$id", component: PopoutAgent }],
    },
    createMemoryHistory({ initialEntries: ["/popout/agent/waiting"] }),
  );
  const wire = new AutoWire({ trustNotRequired: true });
  wire.handlers["agents.get"] = () => task("waiting", "waiting");
  wire.handlers["terminal.list"] = () => ({ rev: "1", items: [shell("t")] });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <RouterProvider router={router} />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  const respond = await screen.findByRole("button", { name: "터미널에서 응답" });
  await userEvent.click(respond);
  expect(screen.getByText("터미널 화면을 여는 중…")).toBeInTheDocument();
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  box.focus();
  fireEvent.compositionStart(box);
  fireEvent.input(box, { target: { value: "이어서 쓸 지시" } });
  fireEvent.compositionEnd(box);
  box.blur();
  expect(document.body).toHaveFocus();
  await act(async () => {
    terminal.release();
    await vi.dynamicImportSettled();
  });
  const input = await screen.findByLabelText("터미널 입력");
  expect(box).toHaveValue("이어서 쓸 지시");
  expect(input).not.toHaveFocus();
  await userEvent.click(respond);
  await waitFor(() => expect(input).toHaveFocus());
  expect(wire.requests("agents.send")).toHaveLength(0);
});

import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { ProjectWire } from "../projects/test-wire";
import { SessionList } from "./SessionList";

test("an exited terminal still exposes record cleanup", async () => {
  const wire = new ProjectWire();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <SessionList
          sessions={[
            {
              id: "dead",
              projectId: "p",
              title: "끝난 작업",
              cwd: "/fixture",
              command: "bash",
              kind: "shell",
              alive: false,
              createdMs: 1,
            },
          ]}
          loading={false}
          failed={false}
          scope={{ kind: "project", id: "p" }}
          onRetry={vi.fn()}
        />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "끝난 작업 메뉴" }));
  expect(await screen.findByRole("menuitem", { name: "터미널 끝내기" })).not.toHaveAttribute("aria-disabled", "true");
  await userEvent.click(screen.getByRole("menuitem", { name: "터미널 끝내기" }));
  await userEvent.click(await screen.findByRole("button", { name: "터미널 끝내기" }));
  await waitFor(() => expect(wire.requests("terminal.close")).toHaveLength(1));
});

test("the shell's resource view opens by session id only after a menu choice", async () => {
  const wire = new ProjectWire();
  const session = {
    id: "shell-here",
    projectId: "p",
    title: "작업 터미널",
    cwd: "/fixture",
    command: "bash",
    kind: "shell" as const,
    alive: true,
    createdMs: 1,
  };
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <SessionList
          sessions={[session]}
          loading={false}
          failed={false}
          scope={{ kind: "project", id: "p" }}
          onRetry={vi.fn()}
        />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "작업 터미널 메뉴" }));
  expect(wire.requests("observe.task_resources")).toHaveLength(0);
  await userEvent.click(await screen.findByRole("menuitem", { name: "자원 상세" }));
  await waitFor(() => expect(wire.requests("observe.task_resources")).toHaveLength(1));
  expect(wire.request("observe.task_resources").params).toEqual({ kind: "terminal", id: "shell-here" });
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

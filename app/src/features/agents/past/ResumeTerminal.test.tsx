import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { ProjectWire } from "../../projects/test-wire";
import { AgentActions } from "../detail/AgentActions";
import { task } from "../test-fixtures";

test("resuming a changed terminal confirms its current session, rights and folder files", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  const moved = { ...task("a", "review"), wasChat: true, toolExited: true, sessionId: "next" };
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentActions task={moved} sessionAlive={false} />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "재개" }));
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.terminal_plan", {
      plan: "fresh",
      needsConfirmation: true,
      session: "next",
      rights: ["--permission-mode"],
      rightsKnown: true,
      generation: 2,
      settingsVersion: 1,
      used: true,
      folderSettings: "confirm",
      folderFiles: ["plugins/new.ts"],
    }),
  );
  const dialog = await screen.findByRole("dialog", { name: "터미널에서 재개할까요?" });
  expect(dialog).toHaveTextContent("next");
  expect(dialog).toHaveTextContent("--permission-mode");
  expect(dialog).toHaveTextContent("plugins/new.ts");
  const resume = within(dialog).getByRole("button", { name: "재개" });
  await userEvent.click(resume);
  expect(wire.requests("agents.resume")).toHaveLength(0);
  await userEvent.click(within(dialog).getByRole("checkbox", { name: /폴더의 도구 설정/ }));
  await userEvent.click(resume);
  await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(1));
  expect(wire.request("agents.resume").params).toEqual({ id: "a", plan: "fresh" });
  await act(async () => wire.reply("agents.resume", task("a")));
});

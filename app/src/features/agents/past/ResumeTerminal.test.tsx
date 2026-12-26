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

test("a moved Claude task confirms the plan for a fresh conversation before recovery", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  const moved = { ...task("a", "review"), wasChat: true, toolExited: true, reason: "claude_conversation_missing" };
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentActions task={moved} sessionAlive={false} />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "새 대화로 시작" }));
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.terminal_plan", {
      plan: "blank",
      needsConfirmation: true,
      rights: [],
      rightsKnown: true,
      generation: 2,
      settingsVersion: 1,
      used: false,
      folderSettings: "confirm",
    }),
  );
  const dialog = await screen.findByRole("dialog", { name: "새 대화로 시작할까요?" });
  expect(dialog).not.toHaveTextContent("이어서 할 대화 ID");
  const start = within(dialog).getByRole("button", { name: "새 대화로 시작" });
  expect(start).toBeDisabled();
  expect(wire.requests("agents.recover_conversation")).toHaveLength(0);
  await userEvent.click(within(dialog).getByRole("checkbox", { name: /폴더의 도구 설정/ }));
  await userEvent.click(start);
  await waitFor(() => expect(wire.requests("agents.recover_conversation")).toHaveLength(1));
  expect(wire.request("agents.recover_conversation").params).toEqual({
    id: "a",
    action: "startNew",
    updatedMs: moved.updatedMs,
    plan: "blank",
  });
});

test("an unsettled terminal switch asks about the verified conversation before resuming", async () => {
  const wire = new ProjectWire({ trustNotRequired: true });
  const ended = { ...task("a", "review"), profile: "codex", toolExited: true, sessionId: "primary" };
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentActions task={ended} sessionAlive={false} />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await userEvent.click(screen.getByRole("button", { name: "재개" }));
  await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.resume").id,
      error: { code: "agents.session_metadata", detail: { diagnostic: "ambiguous" } },
    }),
  );
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.terminal_plan", {
      plan: "verified",
      needsConfirmation: true,
      session: "second",
      rights: [],
      rightsKnown: true,
      generation: 1,
      settingsVersion: 0,
      used: true,
    }),
  );
  const dialog = await screen.findByRole("dialog", { name: "터미널에서 재개할까요?" });
  expect(dialog).toHaveTextContent("second");
  expect(wire.requests("agents.resume")).toHaveLength(1);
  await userEvent.click(within(dialog).getByRole("button", { name: "재개" }));
  await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(2));
  expect(wire.request("agents.resume", 1).params).toEqual({ id: "a", plan: "verified" });
  await act(async () => wire.reply("agents.resume", task("a")));
});

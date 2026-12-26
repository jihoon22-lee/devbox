import { act, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { renderSection } from "../../workbench/test-area";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectWire, projects } from "../projects/test-wire";
import { AgentCommands } from "./AgentCommands";
import { AgentsRoute } from "./AgentsRoute";
import { profiles, task } from "./test-fixtures";

type Task = ReturnType<typeof task>;

/** Answers what has a handler at once; the rest waits for `reply`. */
export class AutoWire extends ProjectWire {
  handlers: Record<string, (params: Record<string, unknown>) => unknown> = {};
  override send(frame: Uint8Array) {
    super.send(frame);
    const message = this.sent.at(-1) as { id: string; method?: string; params: Record<string, unknown> };
    const handler = message.method && this.handlers[message.method];
    if (!handler) return;
    queueMicrotask(() => {
      const result = handler(message.params);
      // A handler that has nothing for it: the task is not there. An answer without either would end the connection.
      const answer =
        result === undefined ? { error: { code: "agents.not_found", detail: message.params } } : { result };
      this.deliver({ type: "response", id: message.id, ...answer });
    });
  }
}

export const shell = (id: string) => ({
  id,
  projectId: "a",
  title: "agent",
  cwd: "/fixture",
  command: "bash",
  kind: "agent",
  alive: true,
  createdMs: 1,
});

/** The agents list beside the one body, as the main window shows them. */
export async function renderAgents(
  tasks: Task[],
  { gets = tasks, around }: { gets?: Task[]; around?: ReactNode } = {},
) {
  const wire = new AutoWire({ trustNotRequired: true });
  Object.assign(wire.handlers, {
    "projects.list": () => ({ rev: "1", items: projects }),
    "agents.list": () => ({ rev: "1", items: tasks }),
    "agents.profiles": () => ({ items: profiles }),
    "agents.get": ({ id }: { id: string }) => gets.find((item) => item.id === id),
    "terminal.list": () => ({
      rev: "1",
      items: tasks.flatMap((item) => (item.terminalId ? [shell(item.terminalId)] : [])),
    }),
  });
  const view = renderSection(<AgentsRoute />, {
    client: wire.client,
    path: "/agents",
    around: (tree) => (
      <ProjectDataProvider>
        {tree}
        <AgentCommands />
        {around}
      </ProjectDataProvider>
    ),
  });
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await screen.findByRole("complementary", { name: "목록" });
  return { wire, view };
}

export const settle = () => act(async () => {});

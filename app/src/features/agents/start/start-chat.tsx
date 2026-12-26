import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChatSupport } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useCurrentProject } from "../../projects/store";
import { projects } from "../../projects/test-wire";
import { NewTaskDialog } from "../NewTaskDialog";
import { profiles } from "../test-fixtures";
import { type AgentDraft, useAgentsUi } from "../ui";
import { StartWire } from "./start-wire";
import { useStartDraft } from "./startDraft";

/** Every test starts from an empty form of project a. */
export function emptyForm() {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  useStartDraft.getState().clear();
  localStorage.clear();
  useCurrentProject.getState().set("a");
}

/**
 * The start dialog with its lists read, or without the projects' one (`listed`). `support` answers
 * every `agents.capabilities`; `null` leaves the question to the test.
 */
export async function openStart(support: ChatSupport | null, filled?: AgentDraft, listed = true, tools = profiles) {
  useAgentsUi.getState().setCreating(true, filled, null);
  const wire = new StartWire({});
  wire.capabilities = support;
  let qc!: QueryClient;
  function Cache() {
    qc = useQueryClient();
    return null;
  }
  const created = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      <Cache />
      <NewTaskDialog open onOpenChange={vi.fn()} onCreated={created} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () => {
    if (listed) wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.profiles", { items: tools });
  });
  await waitFor(() => expect(wire.requests("agents.capabilities").length).toBeGreaterThan(0));
  return { wire, view, qc, created };
}

export const radio = (name: "대화" | "터미널") => screen.getByRole("radio", { name });
export const startButton = () => screen.getByRole("button", { name: "시작" });

export async function pickTool(label: string) {
  act(() => screen.getByRole("combobox", { name: "도구" }).focus());
  await userEvent.keyboard("{Enter}");
  await userEvent.click(await screen.findByRole("option", { name: label }));
}

export async function pickProject(name: string) {
  act(() => screen.getByRole("combobox", { name: "프로젝트" }).focus());
  await userEvent.keyboard("{Enter}");
  await userEvent.click(await screen.findByRole("option", { name }));
}

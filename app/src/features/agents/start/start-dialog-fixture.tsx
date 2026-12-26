import { act, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import type { StartSource } from "../../../shell/startSource";
import { useCurrentProject } from "../../projects/store";
import { projects } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { NewTaskDialog } from "../NewTaskDialog";
import { profiles, task } from "../test-fixtures";
import { type AgentDraft, useAgentsUi } from "../ui";
import { StartWire } from "./start-wire";
import { useStartDraft } from "./startDraft";

const antigravity = { ...profiles[0]!, id: "antigravity", label: "Antigravity", hooks: "antigravity" as const };
export const STORAGE = "devbox.startDraft";

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  useStartDraft.getState().clear();
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
});
afterEach(() => useAgentsUi.getState().setCreating(false));

function Host({ created }: { created: (id: string) => void }) {
  const { creating, setCreating } = useAgentsUi();
  return <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={created} />;
}

interface Options {
  filled?: AgentDraft;
  source?: StartSource | null;
  scope?: string;
  items?: typeof projects | null | "fail";
  tasks?: ReturnType<typeof task>[];
  answers?: StartWire["answers"];
}
/** Opens the form the way the app does: the request is in place before the form mounts. */
export async function open({ filled, source = null, scope, items = projects, tasks, answers }: Options = {}) {
  useCurrentProject.getState().set(scope);
  useAgentsUi.getState().setCreating(true, filled, source);
  const wire = new StartWire({});
  Object.assign(wire.answers, answers);
  const created = vi.fn();
  const view = render(
    <RpcProvider client={wire.client}>
      {tasks ? (
        <AgentDataProvider>
          <Host created={created} />
        </AgentDataProvider>
      ) : (
        <Host created={created} />
      )}
    </RpcProvider>,
  );
  const lists = async () => {
    await waitFor(() => expect(wire.requests("agents.profiles").length).toBeGreaterThan(0));
    await act(async () => {
      wire.reply("agents.profiles", { items: [...profiles, antigravity] });
      if (items === "fail") wire.fail("projects.list");
      else if (items) wire.reply("projects.list", { rev: "1", items });
      if (tasks) wire.reply("agents.list", { rev: "1", items: tasks, nextCursor: null });
    });
  };
  // While the form asks about a written draft, it reads nothing yet.
  if (!screen.queryByRole("dialog", { name: "쓰던 초안을 바꿀까요?" })) await lists();
  return { wire, created, view, lists };
}
export const prompt = () => screen.getByLabelText("지시문");

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Command, createCommandGroup } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { mainWindow } from "../../shell/mainWindow";
import { activeSource, type StartSource } from "../../shell/startSource";
import { useToasts } from "../../ui";
import { composing } from "../../workbench/input";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { ConnectionsHost, connectionsCommand } from "../connections/ConnectionsHost";
import { WorkflowHost, workflowCommand } from "../workflows/WorkflowHost";
import { WorkspaceHost, workspaceCommand } from "../workspaces/WorkspaceHost";
import { useAgentData } from "./AgentData";
import { askForRequest } from "./chat/requested";
import { canStop, stopHere } from "./chat/stop";
import { displayedState } from "./inbox";
import { IMPORT } from "./limits";
import { nextWaiting, stateLabel, type ToolProfile, toolLabel } from "./model";
import { NewTaskDialog } from "./NewTaskDialog";
import { ImportDialog } from "./past/ImportDialog";
import { MoveNotices } from "./past/MoveNotices";
import { agentCursor, useAgentsUi } from "./ui";

interface TaskCommand {
  taskId: string;
  title: string;
  profile: string;
  profiles: ToolProfile[] | undefined;
  state: string;
  command: Command;
}

/** A look at a task: the next one may take its tab. */
const look = (id: string) => void openTarget({ kind: "agent", id }, { place: "preview" });

export function AgentCommands({
  forward,
  allowImport = IMPORT,
}: {
  allowImport?: boolean;
  forward?: (
    request: "agents.nextWaiting" | "agents.history" | { newAgent: StartSource | null } | { agent: string },
  ) => void;
}) {
  const data = useAgentData();
  const { creating, setCreating } = useAgentsUi();
  const groups = useRef(data.groups);
  useLayoutEffect(() => {
    groups.current = data.groups;
  }, [data.groups]);
  useLayoutEffect(() => {
    if (forward) return;
    agentCursor.next = () => {
      const active = activePane(useWorkbench.getState().layout);
      return nextWaiting(groups.current, active?.kind === "agent" ? active.id : undefined);
    };
    agentCursor.position = (id) => {
      const row = groups.current.find((g) => g.key === "attention")?.items.find((t) => t.id === id);
      return row ? (row.inbox?.request ?? row.attention?.request) : null;
    };
    return () => {
      agentCursor.position = undefined;
      agentCursor.next = undefined;
    };
  }, [forward]);
  const bindings = useMemo<Binding[]>(
    () => [
      {
        id: "agents.new",
        code: "KeyN",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "새 에이전트 작업",
        // Only the form: the section and the body stay until a task has started.
        run: () => (forward ? forward({ newAgent: activeSource() ?? null }) : setCreating(true)),
      },
      {
        id: "agents.nextWaiting",
        code: "KeyJ",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "다음 요청이나 새 결과",
        run: () => {
          if (forward) return forward("agents.nextWaiting");
          const id = agentCursor.next?.();
          if (!id) return;
          look(id);
          const request = agentCursor.position?.(id);
          if (request !== null) askForRequest(id, request);
        },
      },
      {
        id: "chat.stop",
        code: "KeyX",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "답변 중단",
        // Of this window, also in a popout. Without an answer to stop a shell or an editor gets the key.
        enabled: canStop,
        run: () => {
          if (!stopHere()) useToasts.getState().push({ tone: "warn", title: "현재 칸에 중단할 답변이 없습니다" });
        },
      },
    ],
    [setCreating, forward],
  );
  useKeymap(bindings);
  const past = useMemo<Command>(
    () => ({
      id: "agents.history",
      label: "지난 대화",
      run: () => (forward ? forward("agents.history") : void openTarget({ kind: "page", name: "agents-history" })),
    }),
    [forward],
  );
  const [importing, setImporting] = useState(false);
  const bring = useMemo<Command>(
    () => ({
      id: "agents.import",
      label: "대화 가져오기",
      run: () => {
        if (!composing()) setImporting(true);
      },
    }),
    [],
  );
  const [group] = useState(createCommandGroup);
  const cache = useRef<TaskCommand[]>([]);
  const profiles = data.profiles.data?.items;
  useEffect(() => group.clear, [group]);
  useEffect(() => {
    const commands: Command[] = bindings.map((binding) => ({
      id: binding.id,
      label: binding.label,
      keys: ["Ctrl", "Shift", binding.code.slice(3)],
      ...(binding.id === "chat.stop" && { pane: true as const }),
      run: binding.run,
    }));
    commands.push(past);
    if (allowImport) commands.push(bring);
    if (!forward && mainWindow()) commands.push(workspaceCommand, workflowCommand, connectionsCommand);
    let index = 0;
    for (const task of forward ? [] : data.tasks) {
      if (task.state === "closed") continue;
      const { id: taskId, title, profile } = task;
      const state = stateLabel(displayedState(task), task.firstInstruction);
      const cached = cache.current[index];
      if (
        cached?.taskId === taskId &&
        cached.title === title &&
        cached.profile === profile &&
        cached.profiles === profiles &&
        cached.state === state
      ) {
        commands.push(cached.command);
      } else {
        const id = `agents.open.${taskId}`;
        const label = `작업으로 이동: ${title} · ${toolLabel(profiles, profile)} · ${state}`;
        const existing = group.get(id);
        const command =
          existing?.label === label ? existing : { id, label, fallbackGroup: "agents.open", run: () => look(taskId) };
        cache.current[index] = { taskId, title, profile, profiles, state, command };
        commands.push(command);
      }
      index++;
    }
    cache.current.length = index;
    group.replace(commands);
  }, [bindings, past, allowImport, bring, data.tasks, profiles, group, forward]);
  // In a popout the started task belongs to the main window.
  const started = (id: string) => (forward ? forward({ agent: id }) : void openTarget({ kind: "agent", id }));
  return (
    <>
      <MoveNotices />
      {!forward && mainWindow() && <WorkspaceHost />}
      {!forward && mainWindow() && <WorkflowHost />}
      {!forward && mainWindow() && <ConnectionsHost />}
      {allowImport && importing && <ImportDialog onClose={() => setImporting(false)} onOpen={started} />}
      <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={started} />
    </>
  );
}

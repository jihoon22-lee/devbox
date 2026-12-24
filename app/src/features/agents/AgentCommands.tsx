import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Command, createCommandGroup } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { activeSource, type StartSource } from "../../shell/startSource";
import { useAgentData } from "./AgentData";
import { nextWaiting, stateLabel, type ToolProfile, toolLabel } from "./model";
import { NewTaskDialog } from "./NewTaskDialog";
import { useAgentsUi } from "./ui";

interface TaskCommand {
  taskId: string;
  title: string;
  profile: string;
  profiles: ToolProfile[] | undefined;
  state: string;
  command: Command;
}

export function AgentCommands({
  navigate,
  currentId,
  forward,
}: {
  navigate: (id?: string) => void;
  currentId: () => string | undefined;
  forward?: (request: "agents.nextWaiting" | { newAgent: StartSource | null }) => void;
}) {
  const data = useAgentData();
  const { creating, setCreating } = useAgentsUi();
  const actions = useRef({ navigate, currentId, data });
  useLayoutEffect(() => {
    actions.current = { navigate, currentId, data };
  }, [navigate, currentId, data]);
  const bindings = useMemo<Binding[]>(
    () => [
      {
        id: "agents.new",
        code: "KeyN",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "새 에이전트 작업",
        run: () => {
          if (forward) return forward({ newAgent: activeSource() ?? null });
          setCreating(true);
          actions.current.navigate();
        },
      },
      {
        id: "agents.nextWaiting",
        code: "KeyJ",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "다음 입력 대기",
        run: () => {
          if (forward) return forward("agents.nextWaiting");
          const id = nextWaiting(actions.current.data.groups, actions.current.currentId());
          if (id) actions.current.navigate(id);
        },
      },
    ],
    [setCreating, forward],
  );
  useKeymap(bindings);
  const [group] = useState(createCommandGroup);
  const cache = useRef<TaskCommand[]>([]);
  const profiles = data.profiles.data?.items;
  useEffect(() => group.clear, [group]);
  useEffect(() => {
    const commands: Command[] = bindings.map((binding) => ({
      id: binding.id,
      label: binding.label,
      keys: ["Ctrl", "Shift", binding.code.slice(3)],
      run: binding.run,
    }));
    let index = 0;
    for (const task of forward ? [] : data.tasks) {
      if (task.state === "closed") continue;
      const { id: taskId, title, profile } = task;
      const state = stateLabel(task.state, task.firstInstruction);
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
          existing?.label === label
            ? existing
            : { id, label, fallbackGroup: "agents.open", run: () => actions.current.navigate(taskId) };
        cache.current[index] = { taskId, title, profile, profiles, state, command };
        commands.push(command);
      }
      index++;
    }
    cache.current.length = index;
    group.replace(commands);
  }, [bindings, data.tasks, profiles, group, forward]);
  return <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={(id) => actions.current.navigate(id)} />;
}

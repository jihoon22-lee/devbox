import { useEffect, useMemo, useRef } from "react";
import { useCommands } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { useAgentData } from "./AgentData";
import { nextWaiting, stateLabel, toolLabel } from "./model";
import { NewTaskDialog } from "./NewTaskDialog";
import { useAgentsUi } from "./ui";
export function AgentCommands({
  navigate,
  currentId,
  forward,
}: {
  navigate: (id?: string) => void;
  currentId: () => string | undefined;
  forward?: (command: "agents.new" | "agents.nextWaiting") => void;
}) {
  const data = useAgentData();
  const { creating, setCreating } = useAgentsUi();
  const actions = useRef({ navigate, currentId, data });
  actions.current = { navigate, currentId, data };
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
          if (forward) return forward("agents.new");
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
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const cleanups = bindings.map((binding) =>
      register({
        id: binding.id,
        label: binding.label,
        keys: ["Ctrl", "Shift", binding.code.slice(3)],
        run: binding.run,
      }),
    );
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [bindings, register]);
  const profiles = data.profiles.data?.items;
  useEffect(() => {
    if (forward) return;
    const cleanups = data.tasks
      .filter((task) => task.state !== "closed")
      .map((task) =>
        register({
          id: `agents.open.${task.id}`,
          label: `작업으로 이동: ${task.title} · ${toolLabel(profiles, task.profile)} · ${stateLabel(task.state, task.firstInstruction)}`,
          run: () => actions.current.navigate(task.id),
        }),
      );
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [data.tasks, profiles, register, forward]);
  return <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={(id) => actions.current.navigate(id)} />;
}

import { createContext, lazy, type ReactNode, Suspense, useContext, useState } from "react";
import { mainWindow } from "../../../shell/mainWindow";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";
import { type AgentTask, isChat } from "../model";

const Dialog = lazy(async () => ({ default: (await import("../../workflows/AutomationDialog")).AutomationDialog }));

const OpenAutomation = createContext<((id: string) => void) | null>(null);

// Keep only the chosen ID here. The header can disappear on a daemon reset,
// while the open editor validates the target again before any new approval.
export function TaskAutomation({ children }: { children: ReactNode }) {
  const [target, open] = useState<string>();
  return (
    <OpenAutomation.Provider value={open}>
      {children}
      {target && (
        <Suspense fallback={<span role="status">자동 실행 열기…</span>}>
          <Dialog task={target} onClose={() => open(undefined)} />
        </Suspense>
      )}
    </OpenAutomation.Provider>
  );
}

export function AutomationButton({ task }: { task: AgentTask }) {
  const open = useContext(OpenAutomation);
  if (
    !mainWindow() ||
    !isChat(task) ||
    task.delegatedBy ||
    task.wasChat ||
    task.imported ||
    !task.projectId ||
    (task.location !== "project" && task.location !== "worktree")
  )
    return null;
  return (
    <Button
      size="sm"
      onClick={() => {
        if (!composing()) open?.(task.id);
      }}
    >
      자동 실행
    </Button>
  );
}

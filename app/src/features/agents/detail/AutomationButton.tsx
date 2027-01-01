import { lazy, Suspense, useState } from "react";
import { mainWindow } from "../../../shell/mainWindow";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";
import { type AgentTask, isChat } from "../model";

const Dialog = lazy(async () => ({ default: (await import("../../workflows/AutomationDialog")).AutomationDialog }));

export function AutomationButton({ task }: { task: AgentTask }) {
  const [open, setOpen] = useState(false);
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
    <>
      <Button
        size="sm"
        onClick={() => {
          if (!composing()) setOpen(true);
        }}
      >
        자동 실행
      </Button>
      {open && (
        <Suspense fallback={<span role="status">자동 실행 열기…</span>}>
          <Dialog task={task.id} onClose={() => setOpen(false)} />
        </Suspense>
      )}
    </>
  );
}

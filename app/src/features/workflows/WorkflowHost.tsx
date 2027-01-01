import { create } from "zustand";
import { mainWindow } from "../../shell/mainWindow";
import { Button, Dialog } from "../../ui";
import { deferredLoad } from "../../ui/deferredScreen";
import { composing } from "../../workbench/input";

const usePanel = create<{ open: boolean; definition?: string }>(() => ({ open: false }));
const useLoad = deferredLoad(() => import("./WorkflowDialog"));
const close = () => usePanel.setState({ open: false, definition: undefined });

export function openWorkflows(definition?: string) {
  if (!mainWindow() || composing() || usePanel.getState().open) return;
  usePanel.setState({ open: true, definition: typeof definition === "string" ? definition : undefined });
}

export const workflowCommand = { id: "agents.workflows", label: "워크플로", run: () => openWorkflows() };

export function WorkflowHost() {
  const { open, definition } = usePanel();
  const { value, retry } = useLoad(open);
  if (!open || !mainWindow()) return null;
  if (value) return <value.WorkflowDialog definition={definition} close={close} />;
  return (
    <Dialog
      open
      title="워크플로"
      onOpenChange={(visible) => {
        if (!visible) close();
      }}
      footer={<Button onClick={close}>닫기</Button>}
    >
      {retry ? (
        <>
          <p role="alert">워크플로를 열 수 없습니다.</p>
          <Button onClick={retry}>다시 확인</Button>
        </>
      ) : (
        <p role="status">워크플로 여는 중…</p>
      )}
    </Dialog>
  );
}

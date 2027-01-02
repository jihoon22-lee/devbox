import { create } from "zustand";
import { mainWindow } from "../../shell/mainWindow";
import { Button, Dialog } from "../../ui";
import { deferredLoad } from "../../ui/deferredScreen";
import { composing } from "../../workbench/input";

const usePanel = create(() => ({ open: false }));
const useLoad = deferredLoad(() => import("./WorkspaceDialog"));
const close = () => usePanel.setState({ open: false });

export function openWorkspaces() {
  if (mainWindow() && !composing()) usePanel.setState({ open: true });
}

export const workspaceCommand = { id: "agents.workspaces", label: "공동 작업 공간", run: openWorkspaces };

export function WorkspaceHost() {
  const open = usePanel((s) => s.open);
  const { value, retry } = useLoad(open);
  if (!open || !mainWindow()) return null;
  if (value) return <value.WorkspaceDialog close={close} />;
  return (
    <Dialog
      open
      title="공동 작업 공간"
      onOpenChange={(visible) => {
        if (!visible) close();
      }}
      footer={<Button onClick={close}>닫기</Button>}
    >
      {retry ? (
        <>
          <p role="alert">공동 작업 공간을 열 수 없습니다.</p>
          <Button onClick={retry}>다시 시도</Button>
        </>
      ) : (
        <p role="status">화면 여는 중…</p>
      )}
    </Dialog>
  );
}

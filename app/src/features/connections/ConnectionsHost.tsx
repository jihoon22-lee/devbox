import { create } from "zustand";
import { mainWindow } from "../../shell/mainWindow";
import { Button, Dialog } from "../../ui";
import { deferredLoad } from "../../ui/deferredScreen";
import { composing } from "../../workbench/input";

const usePanel = create<{ open: boolean; origin: string | null }>(() => ({ open: false, origin: null }));
const useLoad = deferredLoad(() => import("./ConnectionsDialog"));
const close = () => usePanel.setState({ open: false, origin: null });

export function openConnections(origin: string | null = null) {
  if (mainWindow() && !composing() && !usePanel.getState().open) usePanel.setState({ open: true, origin });
}
export const connectionsCommand = { id: "agents.connections", label: "외부 에이전트", run: () => openConnections() };

export function ConnectionsHost() {
  const { open, origin } = usePanel();
  const { value, retry } = useLoad(open);
  if (!open || !mainWindow()) return null;
  if (value) return <value.ConnectionsDialog close={close} origin={origin} />;
  return (
    <Dialog
      title="외부 에이전트"
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={<Button onClick={close}>닫기</Button>}
    >
      {retry ? (
        <>
          <p role="alert">연결 화면을 열 수 없습니다.</p>
          <Button onClick={retry}>다시 시도</Button>
        </>
      ) : (
        <p role="status">화면 여는 중…</p>
      )}
    </Dialog>
  );
}

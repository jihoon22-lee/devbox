import { Button, Dialog } from "../../ui";
import { FolderView } from "../folders/FolderView";

/** The folder of a shell, in a dialog. What ties the view to a window stays here. */
export function SessionFolderDialog({
  session,
  currentPath,
  onClose,
}: {
  session: { id: string; title: string; kind: string };
  currentPath?: string;
  onClose: () => void;
}) {
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={`이 폴더 보기 · ${session.title}`}
      width={1100}
      footer={<Button onClick={onClose}>닫기</Button>}
    >
      {/* The root zoom also scales viewport units, as in Dialog.module.css. */}
      <div style={{ height: "calc(65dvh / var(--ui-zoom, 1))" }}>
        {/* No registering from an agent's shell: it may stand in a work folder, which Devbox removes
            later. The folder of a folder task is registered from that task's [더 보기]. */}
        <FolderView target={{ session: session.id }} currentPath={currentPath} canRegister={session.kind !== "agent"} />
      </div>
    </Dialog>
  );
}

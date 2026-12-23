import { Button, Dialog } from "../../ui";
import { FolderView } from "../folders/FolderView";

/** The folder of a shell, in a dialog. What ties the view to a window stays here. */
export function SessionFolderDialog({
  session,
  currentPath,
  onClose,
}: {
  session: { id: string; title: string };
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
      <div style={{ height: "65vh" }}>
        <FolderView target={{ session: session.id }} currentPath={currentPath} />
      </div>
    </Dialog>
  );
}

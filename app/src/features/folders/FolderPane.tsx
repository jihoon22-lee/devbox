import type { ReactNode } from "react";
import { closeTargets } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { useSessions } from "../terminal/useSessions";
import { FolderView } from "./FolderView";
import type { FolderTarget } from "./useFolderView";

/** The folder of a shell or a task in a pane. What ties the view to the window stays here. */
export function FolderPane({ target }: { target: FolderTarget }): ReactNode {
  const sessions = useSessions({ poll: false });
  const session = "session" in target ? sessions.items.find((item) => item.id === target.session) : undefined;
  return (
    <FolderView
      target={target}
      inPane
      currentPath={session?.currentPath}
      // Not from an agent's shell, nor one the list does not know: it may stand in a work folder, which
      // Devbox removes later. The folder of a folder task is registered from that task's [더 보기].
      canRegister={!!session && session.kind !== "agent"}
      onClose={() => void closeTargets([targetKey({ kind: "folder", ...target })])}
    />
  );
}

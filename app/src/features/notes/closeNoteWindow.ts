import type { CloseRequestedEvent } from "@tauri-apps/api/window";
import { chooseDocumentClose } from "../documents/closePrompt";
import { useDocuments } from "../documents/store";
import { cellsReady, finishCells, releaseCells } from "./database/rowChanges";

/** The native handler already blocks early requests before this listener is installed. */
export function noteCloseHandler(destroy: () => Promise<void>, blocked: () => void) {
  let pending = false;
  return async (event: Pick<CloseRequestedEvent, "preventDefault">) => {
    event.preventDefault();
    if (pending) return;
    pending = true;
    const owner = Symbol();
    try {
      const cells = finishCells(owner);
      if (
        (cells && !(await cells)) ||
        !(await useDocuments.getState().prepareWindowClose(chooseDocumentClose, owner))
      ) {
        blocked();
        return;
      }
      if (!cellsReady()) {
        useDocuments.getState().cancelWindowClose(owner);
        blocked();
        return;
      }
      await destroy();
    } catch {
      useDocuments.getState().cancelWindowClose(owner);
      blocked();
    } finally {
      releaseCells(owner);
      pending = false;
    }
  };
}

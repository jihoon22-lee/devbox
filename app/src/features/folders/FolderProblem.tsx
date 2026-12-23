import { useEffect } from "react";
import type { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import s from "./Folders.module.css";

/** A failed read, shown where its content would be. A dead view is reported to its owner. */
export function FolderProblem({ error, lost }: { error: RpcError; lost: (cause: RpcError) => void }) {
  useEffect(() => {
    if (error.code === "folders.not_found" || error.code === "folders.gone") lost(error);
  }, [error, lost]);
  return (
    <p role="alert" className={s.note}>
      {messageText(error.code, error.detail, error.diagnosticId)}
    </p>
  );
}

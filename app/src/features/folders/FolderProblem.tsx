import { useEffect } from "react";
import type { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import s from "./Folders.module.css";

/** A failed read, shown where its content would be. A dead view is reported to its owner. */
export function FolderProblem({ error, lost }: { error: RpcError; lost: (cause: RpcError) => void }) {
  const reopens = error.code === "folders.not_found" || error.code === "folders.gone";
  useEffect(() => {
    if (reopens) lost(error);
  }, [reopens, error, lost]);
  if (reopens)
    return (
      <p role="status" className={s.note}>
        폴더 보기를 다시 여는 중…
      </p>
    );
  return (
    <p role="alert" className={s.note}>
      {messageText(error.code, error.detail, error.diagnosticId)}
    </p>
  );
}

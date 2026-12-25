import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { FolderDialog } from "../folders/FolderDialog";
import { absoluteFolder, FolderProblem } from "../terminal/newTerminal";
import s from "./DefineDialog.module.css";

/** The folder a personal task or service starts in. It is shown whole, as it is stored. */
export function RunFolderField({ path, onChange }: { path: string; onChange: (path: string) => void }) {
  const client = useRpc();
  const [choosing, setChoosing] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const chosen = useRef(false);
  // The chooser gives no focus back after a confirm; this runs once it is gone.
  useEffect(() => {
    if (choosing || !chosen.current) return;
    chosen.current = false;
    button.current?.focus();
  }, [choosing]);
  const submit = async (typed: string) => {
    try {
      const path = await absoluteFolder(client, typed);
      const folder = await client.call("runtime.resolve_folder", { path });
      chosen.current = true;
      onChange(folder.path);
      setChoosing(false);
    } catch (error) {
      if (error instanceof RpcError) return messageText(error.code, error.detail, error.diagnosticId);
      return error instanceof FolderProblem ? error.message : "폴더를 확인하지 못했습니다. 다시 시도해 주세요.";
    }
  };
  return (
    <fieldset className={s.folder}>
      <legend>실행 폴더</legend>
      {path && <span>{path}</span>}
      <Button ref={button} size="sm" onClick={() => setChoosing(true)}>
        {path ? "폴더 바꾸기" : "폴더 선택…"}
      </Button>
      {choosing && (
        // Portaled dialog events bubble through React; keep them away from the form around this field.
        <span
          style={{ display: "contents" }}
          onSubmit={(event) => event.stopPropagation()}
          onKeyDown={(event) => event.stopPropagation()}
        >
          <FolderDialog
            title="폴더 선택"
            confirmLabel="선택"
            initial={path || "~"}
            onSubmit={submit}
            onClose={() => setChoosing(false)}
          />
        </span>
      )}
    </fieldset>
  );
}

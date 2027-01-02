import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { chooseDocumentClose } from "../features/documents/closePrompt";
import { useDocuments } from "../features/documents/store";
import { prepareApiQuit } from "../features/tools/api/quitGuard";
import { EditorQuitDialog, editorsReady, prepareEditorQuit } from "./editorQuit";
import { createQuitPreparation } from "./quitPreparation";

/** Also mounted before ConnectionGate: every note-bearing WebView must explicitly ACK. */
export function NativeQuitPreparation() {
  const [error, setError] = useState<"api" | "documents" | "editors">();
  useEffect(() => {
    const label = getCurrentWindow().label;
    if (label !== "main" && !label.startsWith("popout-note-") && !label.startsWith("popout-code-")) return;
    let disposed = false;
    let lease: number | undefined;
    const offs: (() => void)[] = [];
    const prepareMain = (signal: AbortSignal) => {
      const api = () => prepareApiQuit(signal, () => setError("api"));
      const editors = prepareEditorQuit(signal, () => setError("editors"));
      return editors ? editors.then((ok) => ok && !signal.aborted && (api() ?? true)) : api();
    };
    const preparation = createQuitPreparation(
      {
        prepareWindowClose: (_, owner) => useDocuments.getState().prepareWindowClose(chooseDocumentClose, owner),
        abortWindowClose: (owner) => useDocuments.getState().abortWindowClose(owner),
        cancelWindowClose: (owner) => useDocuments.getState().cancelWindowClose(owner),
      },
      async (round, safe) => {
        if (lease === undefined) throw new Error("quit registration missing");
        await invoke("quit_prepared", { round, lease, safe });
      },
      () => {
        if (!disposed) setError("documents");
      },
      label === "main" ? prepareMain : undefined,
      label === "main" ? editorsReady : undefined,
    );
    void (async () => {
      try {
        for (const [name, receive] of [
          [
            "devbox://prepare-quit",
            (round: number) => {
              setError(undefined);
              void preparation.prepare(round);
            },
          ],
          ["devbox://cancel-quit", (round: number) => preparation.cancel(round)],
        ] as const) {
          // The default Any target would also receive the earlier capture-only request.
          const off = await listen<number>(
            name,
            ({ payload }) => {
              if (!disposed) receive(payload);
            },
            { target: label },
          );
          if (disposed) {
            off();
            return;
          }
          offs.push(off);
        }
        lease = await invoke<number>("quit_window_ready");
        if (disposed) await invoke("quit_window_not_ready", { lease });
      } catch {
        if (!disposed) setError("documents");
      }
    })();
    return () => {
      disposed = true;
      offs.forEach((off) => off());
      preparation.dispose();
      if (lease !== undefined) void invoke("quit_window_not_ready", { lease }).catch(() => {});
    };
  }, []);
  return (
    <>
      <EditorQuitDialog />
      {error && (
        <p role="alert">
          {error === "api"
            ? "API 변경을 확인하지 못해 종료를 취소했습니다. 입력과 저장을 마친 뒤 다시 시도하세요."
            : error === "editors"
              ? "작성 중인 입력을 확인하지 못해 종료를 취소했습니다. 입력과 요청 처리를 마친 뒤 다시 시도하세요."
              : "문서를 안전하게 닫지 못해 종료를 취소했습니다. 연결과 저장 상태를 확인하고 다시 시도하세요."}
        </p>
      )}
    </>
  );
}

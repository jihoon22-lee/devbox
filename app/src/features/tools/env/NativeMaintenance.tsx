import { invoke } from "@tauri-apps/api/core";
import { useRef, useState } from "react";
import { Button, ConfirmDialog, useToasts } from "../../../ui";

type Action = "redeploy_wsl" | "cleanup_wsl";
// [다시 설정] is also offered outside 앱 진단 (startup problems), so its copy avoids "데몬".
const ACTIONS = {
  redeploy_wsl: {
    title: "다시 설정",
    body: "내장 WSL 실행 파일을 다시 배치하고 이 채널의 WSL 쪽 devbox를 다시 시작합니다.",
  },
  cleanup_wsl: {
    title: "WSL 쪽 정리",
    body: "이 채널의 터미널 세션을 종료하고 WSL 서비스와 실행 파일을 삭제합니다. 데이터·설정과 다른 채널은 보존합니다. 정리 후 WSL 연결은 멈춥니다.",
  },
};
/** What failed, carried by the native error: [다시 설정]'s failed setup step, say. */
const detailOf = (error: unknown) =>
  error && typeof error === "object" && "detail" in error && typeof error.detail === "string" ? error.detail : "";
/** The confirmation, single-run guard and result notice of the WSL maintenance commands. */
export function useWslMaintenance() {
  const [action, setAction] = useState<Action | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [detail, setDetail] = useState("");
  const running = useRef(false);
  const execute = async () => {
    if (!action || running.current) return;
    running.current = true;
    setBusy(true);
    setAction(null);
    setNotice("");
    setDetail("");
    try {
      await invoke(action);
      if (action === "cleanup_wsl")
        useToasts.getState().push({ tone: "ok", title: "WSL 쪽 정리가 완료되었습니다. 데이터와 설정은 보존했습니다." });
      setNotice(
        action === "cleanup_wsl"
          ? "WSL 쪽 정리가 완료되었습니다. 데이터와 설정은 남아 있습니다."
          : "WSL 다시 설정을 완료했습니다. 다시 연결되면 상태를 새로 읽습니다.",
      );
    } catch (error) {
      setNotice("작업을 완료하지 못했습니다. 연결 상태와 설치 환경을 확인해 주세요.");
      setDetail(detailOf(error));
    } finally {
      running.current = false;
      setBusy(false);
    }
  };
  return {
    native: "__TAURI_INTERNALS__" in window,
    busy,
    notice,
    /** Shown under `notice`, the way the connection screen's details show a failed step. */
    detail: detail && (
      <pre style={{ margin: 0, whiteSpace: "pre-wrap", overflowWrap: "anywhere", fontSize: "var(--text-xs)" }}>
        {detail}
      </pre>
    ),
    request: (next: Action) => setAction(next),
    dialog: (
      <ConfirmDialog
        tone={action === "redeploy_wsl" ? "primary" : "danger"}
        open={action !== null}
        title={action ? ACTIONS[action].title : "설치 관리"}
        body={action ? ACTIONS[action].body : ""}
        confirmLabel="실행"
        disabled={busy}
        onConfirm={() => void execute()}
        onCancel={() => setAction(null)}
      />
    ),
  };
}
export function NativeMaintenance() {
  const { native, busy, notice, detail, request, dialog } = useWslMaintenance();
  return (
    <section aria-label="WSL 설치 관리">
      <h3>WSL 설치 관리</h3>
      <Button disabled={busy || !native} onClick={() => request("redeploy_wsl")}>
        다시 설정
      </Button>{" "}
      <Button disabled={busy || !native} onClick={() => request("cleanup_wsl")}>
        WSL 쪽 정리
      </Button>
      {!native && <p>Windows 앱에서 설치를 관리할 수 있습니다.</p>}
      {notice && <p role="status">{notice}</p>}
      {detail}
      {dialog}
    </section>
  );
}

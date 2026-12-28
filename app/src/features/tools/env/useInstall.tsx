import { type ReactNode, useRef, useState } from "react";
import { ConfirmDialog } from "../../../ui";
import { useCreateRecovery } from "../../terminal/CreateRecovery";
import { openPopout } from "../../terminal/popout";
import { type ExecutablePlan, executeInstallation, installationDetails } from "./installAction";

export const WINDOWS_STARTED = "Windows 설치 창을 열었습니다";

/** The confirmation and the run of an installation; nothing starts before [실행]. */
export function useInstall(): {
  ask(plan: ExecutablePlan): void;
  busy: boolean;
  notice: string;
  sessionId: string | null;
  dialog: ReactNode;
} {
  const terminal = useCreateRecovery();
  const [selected, setSelected] = useState<ExecutablePlan | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [sessionId, setSessionId] = useState<string | null>(null);
  const running = useRef(false);
  const confirm = async () => {
    if (!selected || running.current) return;
    running.current = true;
    setBusy(true);
    setSelected(null);
    setNotice("");
    setSessionId(null);
    try {
      const session = await executeInstallation(selected, terminal.create);
      if (session) {
        setSessionId(session.id);
        try {
          await openPopout("terminal", session.id);
          setNotice("설치 터미널을 열었습니다");
        } catch {
          setNotice("설치가 시작되었습니다. 터미널을 열어 출력을 확인해 주세요.");
        }
      } else setNotice(WINDOWS_STARTED);
    } catch {
      setNotice("설치 요청 결과를 확인하지 못했습니다. 중복 실행 전에 터미널과 설치 창을 확인해 주세요.");
    } finally {
      running.current = false;
      setBusy(false);
    }
  };
  const detail = selected ? installationDetails(selected) : null;
  return {
    ask: setSelected,
    busy,
    notice,
    sessionId,
    dialog: terminal.dialog ?? (
      <ConfirmDialog
        open={selected !== null}
        title={detail?.title ?? "설치"}
        body={detail?.body ?? ""}
        confirmLabel="실행"
        tone="primary"
        disabled={busy}
        onConfirm={() => void confirm()}
        onCancel={() => setSelected(null)}
      >
        <pre>{detail?.command}</pre>
      </ConfirmDialog>
    ),
  };
}

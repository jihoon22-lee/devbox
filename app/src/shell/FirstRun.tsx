import { useRef, useState } from "react";
import { Button, Dialog } from "../ui";

export function FirstRun({
  onDone,
  onCancel,
}: {
  onDone: (choice: { autostart: boolean }) => Promise<void>;
  onCancel: () => void;
}) {
  const [autostart, setAutostart] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const pending = useRef(false);
  const submit = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError(false);
    try {
      await onDone({ autostart });
    } catch {
      setError(true);
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      title="devbox 시작하기"
      onOpenChange={(open) => !open && !pending.current && onCancel()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus({ preventScroll: true });
      }}
      footer={
        <>
          <Button ref={cancel} disabled={busy} onClick={onCancel}>
            나중에
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void submit()}>
            시작하기
          </Button>
        </>
      }
    >
      <p>devbox가 트레이에서 실행되는 동안에는 입력이 없어도 WSL 연결과 작업이 유지됩니다.</p>
      <p>앱을 완전히 종료하고 다른 WSL 연결도 없으면 기본 설정에서 약 15초 뒤 배포판과 작업이 멈출 수 있습니다.</p>
      <details>
        <summary>앱 종료 후에도 WSL 작업 유지하기</summary>
        <p>
          Windows 사용자 폴더의 <code>%UserProfile%\.wslconfig</code> 파일에서 <code>[general]</code> 절의{" "}
          <code>instanceIdleTimeout</code>을 <code>-1</code>로 설정하면 유휴 상태의 배포판을 계속 실행할 수 있습니다.
        </p>
      </details>
      <label>
        <input
          type="checkbox"
          checked={autostart}
          disabled={busy}
          onChange={(event) => setAutostart(event.target.checked)}
        />{" "}
        Windows 시작 시 devbox 실행
      </label>
      {error && <p role="alert">설정을 저장하지 못했습니다. 다시 시도하세요.</p>}
    </Dialog>
  );
}

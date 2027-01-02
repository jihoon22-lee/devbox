import { useEffect, useRef } from "react";
import type { CaptureDraft } from "../features/capture/capture";
import type { AutomationStatus } from "../rpc/gen/rpc";
import { Button, Dialog } from "../ui";
import { automationNotice } from "./automationStatus";

/** What a full quit would end or drop. */
export interface QuitReasons {
  /** Open agent tasks; `null` while the count is not known. */
  tasks: number | null;
  capture: CaptureDraft | null;
  automation: AutomationStatus | null;
  automaticChanged?: boolean;
  changed?: boolean;
  failed?: boolean;
}

function sentences({ tasks, capture, changed, failed, automation, automaticChanged }: QuitReasons): string[] {
  const out: string[] = [];
  if (tasks === null) out.push("실행 중인 작업을 확인하지 못했습니다.");
  else if (tasks > 0) out.push(`에이전트 ${tasks}개가 실행 중입니다.`);
  out.push("앱을 끄면 에이전트 작업·서비스·터미널이 WSL과 함께 종료될 수 있습니다.");
  if (failed) out.push("종료를 취소했습니다. 작성 중인 입력과 빠른 캡처, 열린 문서를 확인하고 다시 시도하세요.");
  else if (!capture) out.push("빠른 캡처 초안을 확인하지 못했습니다. 잠시 후 다시 시도하세요.");
  if (changed) out.push("빠른 캡처 내용이 바뀌었습니다. 다시 확인하세요.");
  if (capture?.hasDraft) out.push("빠른 캡처에 저장하지 않은 초안이 있습니다. 종료하면 사라집니다.");
  if (automaticChanged) out.push("자동 실행 상태가 바뀌었습니다. 다시 확인하세요.");
  const notice = automationNotice(automation);
  if (notice) out.push(notice);
  return out;
}

/** The tray quit's confirmation; [취소] has the first focus. [캡처 열기] shows the draft instead of quitting. */
export function QuitConfirmation({
  reasons,
  busy,
  onCancel,
  onOpenCapture,
  onConfirm,
}: {
  reasons: QuitReasons | undefined;
  busy: "checking" | "committing" | undefined;
  onCancel(): void;
  onOpenCapture(): void;
  onConfirm(): void;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const draft = reasons?.capture?.hasDraft === true;
  // Even a change between two non-empty drafts requires a fresh decision.
  useEffect(() => {
    if (reasons) cancel.current?.focus({ preventScroll: true });
  }, [reasons]);
  return (
    <Dialog
      open={reasons !== undefined}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus({ preventScroll: true });
      }}
      onOpenChange={(open) => !open && onCancel()}
      title="devbox 종료"
      description={reasons && sentences(reasons).join(" ")}
      footer={
        <>
          <Button ref={cancel} disabled={busy === "committing"} onClick={onCancel}>
            취소
          </Button>
          {(draft || !reasons?.capture) && (
            <Button disabled={!!busy} onClick={onOpenCapture}>
              캡처 열기
            </Button>
          )}
          <Button
            variant={reasons?.capture ? "danger" : "primary"}
            disabled={!!busy}
            onClick={(event) => {
              // A double click's second click may land after [종료] turned into [버리고 종료].
              // Key presses (Enter, Space) have detail 0 and still confirm.
              if (event.detail <= 1) onConfirm();
            }}
          >
            {!reasons?.capture ? "다시 시도" : draft ? "버리고 종료" : "종료"}
          </Button>
        </>
      }
    />
  );
}

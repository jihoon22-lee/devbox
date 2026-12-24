import { useEffect, useRef } from "react";
import type { AgentsError, TrustChoice } from "../../../rpc/gen/rpc";
import { Button, Dialog } from "../../../ui";
import s from "./Chat.module.css";
import type { AskedWorktree } from "./useAskFirst";

/** File names that are drawn; the rest is counted. */
const SHOWN = 50;

/** Whether the tool may use the settings files of this folder. */
export function TrustDialog({
  detail,
  verb,
  worktree,
  round,
  busy,
  onAnswer,
  onCancel,
}: {
  detail: Extract<AgentsError, { code: "agents.folder_trust" }>["detail"];
  verb: string;
  worktree?: AskedWorktree;
  round: number;
  busy: boolean;
  onAnswer: (choice: TrustChoice) => void;
  onCancel: () => void;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const focusCancel = () => cancel.current?.focus({ preventScroll: true });
  // A new list in the same dialog is a new question.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` is what asks again.
  useEffect(focusCancel, [round]);
  const files = detail.files.slice(0, SHOWN);
  const more = detail.more + detail.files.length - files.length;
  // The request is already sent: its answer would be hidden by closing now.
  const leave = () => !busy && onCancel();
  return (
    <Dialog
      open
      title="이 폴더의 도구 설정을 쓸까요?"
      onOpenChange={(open) => !open && leave()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        focusCancel();
      }}
      footer={
        <>
          <Button ref={cancel} aria-disabled={busy || undefined} onClick={leave}>
            취소
          </Button>
          {detail.without && (
            <Button disabled={busy} onClick={() => onAnswer("without")}>
              설정 없이 {verb}
            </Button>
          )}
          <Button variant="primary" disabled={busy} onClick={() => onAnswer("use")}>
            이 폴더의 설정을 쓰고 {verb}
          </Button>
        </>
      }
    >
      {/* Always the project's folder, also for a task that runs in a work folder. */}
      <p className={s.text}>{detail.folder}</p>
      {worktree?.workdir && <p className={s.text}>이 작업의 작업 폴더: {worktree.workdir}</p>}
      <ul className={s.text}>
        {files.map((file) => (
          <li key={file}>{file}</li>
        ))}
      </ul>
      {more > 0 && <p>외 {more}개</p>}
      {detail.note && <p className={s.text}>{detail.note}</p>}
      <p>이 파일은 명령을 실행하거나, 묻지 않고 실행할 수 있는 명령을 늘릴 수 있습니다. 믿는 폴더일 때만 쓰세요.</p>
      <p>답은 이 폴더에 저장합니다. 파일의 내용이 바뀌어도 다시 묻지 않고, 새 설정 파일이 생기면 다시 묻습니다.</p>
      {worktree && (
        <p>이 프로젝트에서 만드는 작업 폴더에도 같은 답을 씁니다. 다른 브랜치의 파일은 내용이 다를 수 있습니다.</p>
      )}
    </Dialog>
  );
}

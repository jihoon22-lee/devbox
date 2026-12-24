import type { AgentsError } from "../../../rpc/gen/rpc";
import { ConfirmDialog } from "../../../ui";
import s from "./Chat.module.css";

/** What would end with the tool, before it does. */
export function StillRunningDialog({
  detail,
  verb,
  round,
  busy,
  onConfirm,
  onCancel,
}: {
  detail: Extract<AgentsError, { code: "agents.work_running" }>["detail"];
  verb: string;
  round: number;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const more = detail.total - detail.items.length;
  return (
    <ConfirmDialog
      open
      title="아직 실행 중인 작업이 있습니다"
      body={detail.turn ? "답변 중입니다. 계속하면 이 답변이 중단됩니다." : ""}
      confirmLabel={`모두 끝내고 ${verb}`}
      disabled={busy}
      cancelDisabled={busy}
      focusCancel={round}
      onConfirm={onConfirm}
      // The request is already sent: its answer would be hidden by closing now.
      onCancel={() => !busy && onCancel()}
    >
      <ul className={s.text}>
        {detail.items.map((item, index) => (
          // By place: two of the same command are two lines, and the list is replaced as a whole.
          <li key={index}>{item}</li>
        ))}
      </ul>
      {more > 0 && <p>외 {more}개</p>}
      {!detail.known && <p>실행 중인 것을 모두 확인하지 못했습니다. 보이지 않는 작업도 함께 끝날 수 있습니다.</p>}
    </ConfirmDialog>
  );
}

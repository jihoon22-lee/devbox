import type { AgentsError } from "../../../rpc/gen/rpc";
import { AskDialog } from "./AskDialog";
import s from "./Chat.module.css";
import { shown } from "./unseen";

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
    <AskDialog
      title="아직 실행 중인 작업이 있습니다"
      description={detail.turn ? "답변 중입니다. 계속하면 이 답변이 중단됩니다." : undefined}
      yes={[{ key: "stop", label: `모두 끝내고 ${verb}`, variant: "danger", press: onConfirm }]}
      round={round}
      busy={busy}
      onCancel={onCancel}
    >
      <ul className={s.text}>
        {detail.items.map((item, index) => (
          // By place: two of the same command are two lines, and the list is replaced as a whole.
          <li key={index}>{shown(item)}</li>
        ))}
      </ul>
      {more > 0 && <p>외 {more}개</p>}
      {detail.total > 0 && <p>이 작업들이 새로 실행하는 프로그램도 함께 끝납니다.</p>}
      {!detail.known && <p>실행 중인 것을 모두 확인하지 못했습니다. 보이지 않는 작업도 함께 끝날 수 있습니다.</p>}
    </AskDialog>
  );
}

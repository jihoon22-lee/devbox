import { mainWindow } from "../../../shell/mainWindow";
import { Button } from "../../../ui";
import { openWorkflows } from "../../workflows/WorkflowHost";
import { shown } from "../chat/unseen";

export function WorkflowReference({ value, disabled = false }: { value: string; disabled?: boolean }) {
  const match = /^([0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12})#([1-9]\d{0,9})$/.exec(value);
  if (!match) return <p>워크플로 · {shown(value)}</p>;
  return (
    <div>
      <p>
        워크플로 · 버전 {match[2]} · {match[1]}
      </p>
      {mainWindow() ? (
        <Button size="sm" disabled={disabled} onClick={() => openWorkflows(value)}>
          워크플로 구성 복사
        </Button>
      ) : (
        <p>메인 창에서 워크플로 구성을 복사할 수 있습니다.</p>
      )}
      <p>별도 워크플로 초안으로 엽니다. 지시를 보내거나 이전 승인을 가져오지 않습니다.</p>
    </div>
  );
}

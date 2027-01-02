import { useState } from "react";
import { Button, Dialog } from "../../../ui";
import type { StartDraft } from "../start/startDraft";
import s from "./Context.module.css";
import { Selection, useLibrary } from "./Library";
import { Material } from "./material";
import { bytes, draftFrom, formatInstruction } from "./model";
import { WorkflowReference } from "./WorkflowReference";

type Props = { draft: StartDraft; disabled: boolean; change: (patch: Partial<StartDraft>) => void };
export function StartReferences({ draft, disabled, change }: Props) {
  const [open, setOpen] = useState(false);
  const info = draft.context;
  if (draft.past) return null;
  const label = info?.kind === "side" ? "보조 질문" : info?.kind === "handover" ? "인계" : "읽기용 참고 자료";
  const size = bytes(formatInstruction(draft.prompt, info));
  return (
    <div className={s.stack}>
      {draft.invalidContext && (
        <p role="alert">
          저장한 참고 자료를 읽지 못했습니다. 지시문은 보존했습니다. 자료를 다시 선택하거나 제외하세요.
        </p>
      )}
      {info && (
        <details className={s.details}>
          <summary>
            {label} · {info.sources.length}개 · 지시와 합쳐 {size.toLocaleString("ko")}바이트
          </summary>
          {info.workflowId && <WorkflowReference value={info.workflowId} disabled={disabled} />}
          {info.sources.map((source, i) => (
            <Material key={i} source={source} />
          ))}
          <p>시작하기 전에 받는 도구, 권한, 변경된 자료와 실제 전송 내용을 확인합니다.</p>
        </details>
      )}
      {info && size > 65536 && <p role="alert">지시와 자료를 합해 64 KiB 이내로 줄이세요.</p>}
      <div className={s.line}>
        {!draft.handover && (
          <Button size="sm" disabled={disabled} onClick={() => setOpen(true)}>
            {info ? "참고 자료 다시 선택" : "참고 자료 고르기"}
          </Button>
        )}
        {(info || draft.invalidContext) && (
          <Button
            size="sm"
            disabled={disabled}
            onClick={() => change({ context: undefined, invalidContext: undefined })}
          >
            참고 자료 제외
          </Button>
        )}
      </div>
      {open && (
        <Picker
          draft={draft}
          disabled={disabled}
          change={(patch) => {
            change(patch);
            setOpen(false);
          }}
          close={() => setOpen(false)}
        />
      )}
    </div>
  );
}

function Picker({ draft, disabled, change, close }: Props & { close: () => void }) {
  const lib = useLibrary();
  const [approved, setApproved] = useState<string>();
  const replace = !!(
    lib.recipe &&
    (draft.prompt || draft.profile || draft.criteria?.length || draft.delegation || draft.chosen || draft.note)
  );
  const review = JSON.stringify([
    draft.requestId,
    draft.prompt,
    draft.profile,
    draft.delegation,
    draft.chosen,
    draft.criteria,
    lib.version,
  ]);
  const ready = lib.available && (!draft.context || draft.context.kind === "new" || lib.sources.length > 0);
  const apply = async () => {
    if (!ready || disabled || (replace && approved !== review)) return;
    if (!(await lib.checked())) return;
    const next = draftFrom({
      projectId: draft.projectId,
      origin: draft.context?.origin,
      kind: draft.context?.kind ?? "new",
      sources: lib.sources,
      recipe: lib.recipe,
    });
    change({
      context: next.context,
      invalidContext: undefined,
      ...(lib.recipe && {
        profile: next.profile,
        prompt: next.prompt,
        criteria: next.criteria,
        note: undefined,
        chosen: undefined,
        delegation: undefined,
        mode: next.mode,
        modeFilled: undefined,
        sentSettings: undefined,
      }),
    });
  };
  return (
    <Dialog
      open
      title="참고 자료 고르기"
      width={640}
      onOpenChange={(o) => {
        if (!o) close();
      }}
      footer={
        <>
          <Button onClick={close}>취소</Button>
          <Button
            variant="primary"
            disabled={disabled || !ready || (replace && approved !== review)}
            onClick={() => void apply()}
          >
            선택한 자료 사용
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <Selection lib={lib} />
        {draft.context && <p>지금 선택한 항목으로 기존 참고 자료를 바꿉니다.</p>}
        {replace && (
          <label>
            <input
              type="checkbox"
              disabled={lib.checking || disabled}
              checked={approved === review}
              onChange={(e) => setApproved(e.target.checked ? review : undefined)}
            />{" "}
            기존 지시문, 도구, 설정과 완료 조건을 바꾸겠습니다.
          </label>
        )}
      </div>
    </Dialog>
  );
}

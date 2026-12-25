import { AskDialog } from "./AskDialog";
import type { Widening } from "./useAskFirst";

/** Whether the tool may do more than now. */
export function WidenDialog({
  detail: { now, next, note, known, requests },
  round,
  busy,
  onConfirm,
  onCancel,
}: {
  detail: Widening;
  round: number;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const lines = [
    `지금: ${now}`,
    !known && "지금 권한을 목록과 견줄 수 없어 확인합니다.",
    `바꾼 뒤: ${next}`,
    note,
    "이 대화에만 적용합니다.",
    requests && "지금 답을 기다리는 요청에는 따로 답해야 합니다.",
  ];
  return (
    <AskDialog
      title={known ? "권한을 넓힐까요?" : "권한을 바꿀까요?"}
      // Read out with the title: the focus starts on [취소], past all of it.
      description={lines.filter(Boolean).join("\n")}
      yes={[
        {
          key: "widen",
          label: known ? "권한 넓히기" : "권한 바꾸기",
          variant: known ? "danger" : "primary",
          press: onConfirm,
        },
      ]}
      round={round}
      busy={busy}
      onCancel={onCancel}
    />
  );
}

import { type KeyboardEvent, useEffect, useLayoutEffect, useRef } from "react";
import { Button, Dialog } from "../../../ui";
import s from "./Chat.module.css";
import type { Widening } from "./useAskFirst";
import { useStillness } from "./useStillness";

/** Enter that chose in the list may still be down. */
const ignoreHeld = (event: KeyboardEvent) => {
  if (event.repeat) event.preventDefault();
};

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
  const cancel = useRef<HTMLButtonElement>(null);
  const focusCancel = () => cancel.current?.focus({ preventScroll: true });
  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` is what asks again.
  useEffect(focusCancel, [round]);
  const box = useRef<HTMLDivElement>(null);
  const { still, waits } = useStillness(box);
  // biome-ignore lint/correctness/useExhaustiveDependencies: Asked again, it is read again.
  useLayoutEffect(() => still.again(), [still, round]);
  // The request is already sent: its answer would be hidden by closing now.
  const leave = () => !busy && onCancel();
  return (
    <Dialog
      open
      title={known ? "권한을 넓힐까요?" : "권한을 바꿀까요?"}
      onOpenChange={(open) => !open && leave()}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        focusCancel();
      }}
      footer={
        <div ref={box} className={s.buttons}>
          <Button ref={cancel} aria-disabled={busy || undefined} onKeyDown={ignoreHeld} onClick={leave}>
            취소
          </Button>
          <Button
            variant={known ? "danger" : "primary"}
            data-allow="widen"
            aria-disabled={busy || waits || undefined}
            onKeyDown={ignoreHeld}
            onClick={() => {
              if (busy) return;
              if (still.stood("widen")) onConfirm();
              // The press was meant for what stood here before. Nor may the next Enter say yes.
              else focusCancel();
            }}
          >
            {known ? "권한 넓히기" : "권한 바꾸기"}
          </Button>
        </div>
      }
    >
      <p className={s.text}>지금: {now}</p>
      {!known && <p>지금 권한을 목록과 견줄 수 없어 확인합니다.</p>}
      <p className={s.text}>바꾼 뒤: {next}</p>
      {note && <p className={s.text}>{note}</p>}
      <p>이 대화에만 적용합니다.</p>
      {requests && <p>지금 떠 있는 요청에는 따로 답해야 합니다.</p>}
    </Dialog>
  );
}

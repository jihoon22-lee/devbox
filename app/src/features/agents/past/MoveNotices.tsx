import { useState } from "react";
import { create } from "zustand";
import type { ChatConversation, MovedToTerminal } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { contentText } from "../chat/content";
import { useParts, wasDeleted } from "../chat/parts/parts";
import { codeOf, HIDDEN } from "../chat/unseen";
import { latestDraft, useDrafts } from "../detail/drafts";
import { instructionOf } from "../quotes/quote";
import s from "./Past.module.css";
import { permissionName } from "./terminalRights";

interface Notice {
  id: string;
  text: string;
  permission: string;
}
export const useMoves = create<{ notices: Notice[] }>(() => ({ notices: [] }));

/** The reply belongs to this window, even after its tab, or the task itself, went away. */
export function receiveMove(
  chat: ChatConversation,
  { task, withdrawn, carriedPermission, uncarriedPermission }: MovedToTerminal,
) {
  const text = withdrawn.map(contentText).join("\n\n");
  const permission = carriedPermission
    ? `터미널 시작 명령에 ${permissionName(chat, carriedPermission)} 권한을 넣었습니다.`
    : uncarriedPermission
      ? `${permissionName(chat, uncarriedPermission)} 권한을 터미널에 넘기지 못했습니다.`
      : "";
  if (text || permission)
    useMoves.setState(({ notices }) => ({ notices: [...notices, { id: task.id, text, permission }] }));
  if (wasDeleted(task.id)) return;
  useParts.getState().change(task.id, ({ quotes }) => {
    const before = latestDraft(task.id);
    const words = instructionOf([before, text].filter(Boolean).join("\n\n"), quotes);
    if (words !== before) useDrafts.getState().set(task.id, words, true);
    return { images: [], pending: [], quotes: [] };
  });
}

function MoveNotice({ notice }: { notice: Notice }) {
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const close = () => useMoves.setState(({ notices }) => ({ notices: notices.filter((each) => each !== notice) }));
  const copy = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await navigator.clipboard.writeText(notice.text);
      close();
    } catch {
      setBusy(false);
      setFailed(true);
    }
  };
  return (
    <section aria-label="터미널로 옮긴 결과">
      {notice.permission && <p>{notice.permission}</p>}
      {notice.text && (
        <>
          <p>취소한 전송 예약</p>
          <pre>{notice.text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
          {failed && <p role="alert">글을 복사하지 못했습니다.</p>}
          <Button size="sm" aria-disabled={busy || undefined} onClick={() => void copy()}>
            {busy ? "복사하는 중…" : failed ? "다시 시도" : "복사"}
          </Button>
        </>
      )}
      <Button size="sm" onClick={close}>
        안내 닫기
      </Button>
    </section>
  );
}
export function MoveNotices() {
  const notices = useMoves((state) => state.notices);
  return notices.length ? (
    <div className={s.moves}>
      {notices.map((notice) => (
        <MoveNotice key={notice.id} notice={notice} />
      ))}
    </div>
  ) : null;
}

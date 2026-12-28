import { useState } from "react";
import { Button } from "../../../ui";
import { codeOf, HIDDEN } from "../chat/unseen";
import { appendLast, checkedDraft, composingDrafts, dismissMove, moveOf, sameMove, useDrafts } from "../detail/drafts";
import { writing } from "../detail/writing";
import s from "./Past.module.css";

/** A reply might never arrive. Never send or restore these words on reconnect.
 * A terminal owner can insert the backup once after checking what moved. */
export function RecoverMove({ id, terminal }: { id: string; terminal: boolean }) {
  const saved = useDrafts((state) => state.moves[id]);
  const [error, setError] = useState("");
  if (!saved) return null;
  const { text } = saved;
  const recover = async (insert: boolean) => {
    const ok = await writing(() => {
      if (!sameMove(moveOf(id), saved) || composingDrafts.has(id)) return false;
      if (!insert) return dismissMove(id, saved);
      const before = checkedDraft(id);
      if (before === undefined) return false;
      useDrafts.getState().set(id, appendLast(before, text), true, saved);
      return !useDrafts.getState().moves[id];
    });
    if (!ok) setError("저장 상태를 확인하지 못했습니다. 최신 초안과 보관한 글을 확인하세요.");
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setError("");
    } catch {
      setError("글을 복사하지 못했습니다. 보관한 글은 그대로 두었습니다.");
    }
  };
  return (
    <details className={s.recovery}>
      <summary>결과 확인 필요 · 터미널로 옮기기 전에 보관한 전송 예약</summary>
      <p>다시 보내기 전에 작업의 전송 예약과 초안을 확인하세요.</p>
      <pre>{text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
      {terminal && (
        <Button size="sm" onClick={() => void recover(true)}>
          터미널 초안에 넣기
        </Button>
      )}
      <Button size="sm" onClick={() => void copy()}>
        보관한 글 복사
      </Button>
      <Button size="sm" onClick={() => void recover(false)}>
        보관본만 지우기
      </Button>
      {error && <p role="alert">{error}</p>}
    </details>
  );
}

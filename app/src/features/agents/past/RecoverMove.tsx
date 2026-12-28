import { useState } from "react";
import { Button } from "../../../ui";
import { codeOf, HIDDEN } from "../chat/unseen";
import { checkedDrafts } from "../detail/draftStorage";
import { appendLast, checkedDraft, composingDrafts, dismissMove, moveOf, sameMove, useDrafts } from "../detail/drafts";
import { writing } from "../detail/writing";
import { useMoreWriting } from "./moveWriting";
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
      const state = checkedDrafts();
      const before = state && checkedDraft(id, state);
      if (before === undefined) return false;
      useDrafts.getState().set(id, appendLast(before, text), state, saved);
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

/** Independent of the original reservation backup. No edit authorizes terminal input. */
export function RecoverWriting({ id }: { id: string }) {
  const { texts, images } = useMoreWriting(id);
  const words = texts.filter(Boolean);
  const count = new Set(images).size;
  if (!words.length && !count) return null;
  return (
    <details className={s.recovery}>
      <summary>터미널로 옮긴 뒤 남은 글</summary>
      <p>전송 예약을 고쳤거나 전달을 확인하지 못한 글입니다. 다시 보내기 전에 확인하세요.</p>
      {count > 0 && <p>그림 {count}개는 복사되지 않습니다.</p>}
      {words.map((text, index) => (
        <WritingCopy key={text} text={text} number={index + 1} />
      ))}
    </details>
  );
}

function WritingCopy({ text, number }: { text: string; number: number }) {
  const [status, setStatus] = useState<"ready" | "copying" | "copied" | "failed">("ready");
  const preview = text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!));
  const copy = async () => {
    if (status === "copying") return;
    setStatus("copying");
    try {
      await navigator.clipboard.writeText(text);
      setStatus("copied");
    } catch {
      setStatus("failed");
    }
  };
  return (
    <div>
      <pre>{preview}</pre>
      {preview !== text && <p>보이지 않는 문자를 번호로 표시했습니다. 복사하면 원문 그대로 들어갑니다.</p>}
      <Button size="sm" aria-disabled={status === "copying" || undefined} onClick={() => void copy()}>
        {number}번 글 복사
      </Button>
      {status === "copied" && <span role="status">복사했습니다.</span>}
      {status === "failed" && <p role="alert">글을 복사하지 못했습니다. 보관한 글은 그대로 두었습니다.</p>}
    </div>
  );
}

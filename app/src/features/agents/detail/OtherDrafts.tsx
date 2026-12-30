import { useState } from "react";
import { Button } from "../../../ui";
import { codeOf, HIDDEN } from "../chat/unseen";
import s from "../past/Past.module.css";
import { dismissCopy, useDraftCopies } from "./draftCopies";
import { activeEditors } from "./draftInput";

/** Conflicting edits and interrupted selections are plain text for review.
 * No command, attachment or submission is inferred from a copy. */
export function OtherDrafts({ id }: { id: string }) {
  const stored = useDraftCopies((state) => state.copies[id]);
  const owner = activeEditors.get(id)?.owner;
  const copies = owner ? stored?.filter((item) => item.owner !== owner) : stored;
  const waiting = useDraftCopies((state) => state.waiting.get(id));
  const pending =
    waiting &&
    [...waiting].filter(([stamp, text]) => !stored?.some((item) => item.stamp === stamp && item.text === text));
  const failed = useDraftCopies((state) => state.failed[id]);
  const [error, setError] = useState("");
  if (!failed && !copies?.length && !pending?.length) return null;
  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setError("");
    } catch {
      setError("복사하지 못했습니다. 보관한 글을 직접 선택해 복사하세요.");
    }
  };
  return (
    <div className={s.recovery}>
      {pending?.length ? (
        <p role="alert">초안을 저장하지 못했습니다. 이 글은 이 창에만 있습니다. 창을 닫기 전에 글을 복사하세요.</p>
      ) : (
        failed && <p role="alert">초안을 저장하지 못했습니다. 창을 닫기 전에 글을 복사하고 저장 공간을 확인하세요.</p>
      )}
      {pending?.map(([stamp, text]) => (
        <details key={stamp}>
          <summary>아직 저장하지 못한 초안</summary>
          <pre>{text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
          <Button size="sm" onClick={() => void copy(text)}>
            저장하지 못한 글 복사
          </Button>
        </details>
      ))}
      {copies?.map((item) => (
        <details key={item.owner}>
          <summary>초안을 따로 보관했습니다</summary>
          <p>전송 기록과 현재 초안을 확인하세요. 이 글은 자동으로 보내지 않습니다.</p>
          <pre>{item.text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
          <Button size="sm" onClick={() => void copy(item.text)}>
            보관한 글 복사
          </Button>
          <Button
            size="sm"
            onClick={() =>
              void dismissCopy(id, item).then((ok) => setError(ok ? "" : "보관본의 저장 상태를 다시 확인하세요."))
            }
          >
            이 보관본만 지우기
          </Button>
        </details>
      ))}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

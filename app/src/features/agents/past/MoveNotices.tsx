import { useState } from "react";
import { create } from "zustand";
import type { RpcClient } from "../../../rpc/client";
import type { ChatConversation, MovedToTerminal } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { contentText } from "../chat/content";
import { partsOf, storedParts, useParts, wasDeleted } from "../chat/parts/parts";
import { dropUploads, uploadsOf } from "../chat/parts/upload";
import { codeOf, HIDDEN } from "../chat/unseen";
import { appendLast, draftStored, latestDraft, useDrafts } from "../detail/drafts";
import { checkQuotes } from "../quotes/checkQuotes";
import { canChange, instructionOf } from "../quotes/quote";
import { moreWriting } from "./moveWriting";
import s from "./Past.module.css";
import { permissionName } from "./terminalRights";

interface Notice {
  id: string;
  text: string;
  extra: string;
  permission: string;
  images: number;
  files: number;
}
export const useMoves = create<{ notices: Notice[] }>(() => ({ notices: [] }));

/** The reply belongs to this window, even after its tab, or the task itself, went away. */
export async function receiveMove(
  client: RpcClient,
  chat: ChatConversation,
  { task, withdrawn, carriedPermission, uncarriedPermission }: MovedToTerminal,
) {
  const text = withdrawn.map(contentText).join("\n\n");
  const permission = carriedPermission
    ? `터미널 시작 명령에 ${permissionName(chat, carriedPermission)} 권한을 넣었습니다.`
    : uncarriedPermission
      ? `${permissionName(chat, uncarriedPermission)} 권한을 터미널에 넘기지 못했습니다.`
      : "";
  const picked = (storedParts(task.id) ?? partsOf(task.id)).quotes;
  const comparable = picked.filter((q) => canChange(q.source) && q.changed !== "changed" && q.hash);
  const checked = comparable.length ? await checkQuotes(client, comparable) : [];
  const writing = moreWriting(task.id);
  const extra = writing.texts.join("\n\n");
  const missing = new Set([
    ...writing.images,
    ...withdrawn.flatMap((row) => (row.type === "text" ? (row.images ?? []) : [])),
  ]);
  // The user may have picked more files while the move was awaiting its reply.
  if (!wasDeleted(task.id))
    useParts.getState().change(task.id, ({ quotes, images, pending }) => {
      for (const { id } of [...images, ...pending]) missing.add(id);
      const before = latestDraft(task.id);
      const current = quotes.map((q) => {
        if (!canChange(q.source) || q.changed === "changed") return q;
        // A quote added during the read has no comparison. Keep the latest comment in either case.
        const seen = checked.find((row) => row.id === q.id && row.hash === q.hash);
        return { ...q, changed: seen ? seen.changed : ("unknown" as const) };
      });
      const words = instructionOf([before, text].filter(Boolean).join("\n\n"), current, "terminal");
      if (words !== before) useDrafts.getState().set(task.id, words, true);
      return { images: [], pending: [], quotes: quotes.length && !draftStored(task.id, words) ? quotes : [] };
    });
  const files = uploadsOf(task.id).filter((row) => !missing.has(row.image)).length;
  dropUploads([task.id]);
  const images = missing.size;
  if (text || permission || extra || images || files)
    useMoves.setState(({ notices }) => ({
      notices: [...notices, { id: task.id, text, permission, extra, images, files }],
    }));
}

/** A move can have committed even though its reply never reached this window. */
export function RecoverQuotes({ id }: { id: string }) {
  const quotes = useParts((state) => state.parts[id]?.quotes);
  const [failed, setFailed] = useState(false);
  if (!quotes?.length) return null;
  const recover = () => {
    useParts.getState().change(
      id,
      (now) => {
        if (!now.quotes.length) return now;
        const current = now.quotes.map((q) =>
          canChange(q.source) && !q.changed ? { ...q, changed: "unknown" as const } : q,
        );
        const words = appendLast(latestDraft(id), instructionOf("", current, "terminal"));
        useDrafts.getState().set(id, words, true);
        if (!draftStored(id, words)) return now;
        return { ...now, quotes: [] };
      },
      true,
    );
    setFailed(!!partsOf(id).quotes.length);
  };
  return (
    <div>
      <Button size="sm" onClick={recover}>
        인용을 터미널 초안에 넣기
      </Button>
      {failed && <p role="alert">초안을 저장하지 못했습니다. 인용은 그대로 두었습니다.</p>}
    </div>
  );
}

function MoveNotice({ notice }: { notice: Notice }) {
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const close = () => useMoves.setState(({ notices }) => ({ notices: notices.filter((each) => each !== notice) }));
  const copy = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await navigator.clipboard.writeText([notice.text, notice.extra].filter(Boolean).join("\n\n"));
      close();
    } catch {
      setBusy(false);
      setFailed(true);
    }
  };
  return (
    <section aria-label="터미널로 옮긴 결과">
      {notice.permission && <p>{notice.permission}</p>}
      {notice.images > 0 && <p>그림 {notice.images}개는 터미널로 옮기지 못했습니다.</p>}
      {notice.files > 0 && <p>아직 넣지 않은 파일 {notice.files}개는 터미널로 옮기지 못했습니다.</p>}
      {(notice.text || notice.extra) && (
        <>
          {notice.text && (
            <>
              <p>취소한 전송 예약</p>
              <pre>{notice.text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
            </>
          )}
          {notice.extra && (
            <>
              <p>옮기는 동안 고쳤거나 전달을 확인하지 못한 글입니다. 다시 보내기 전에 확인하세요.</p>
              <pre>{notice.extra.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
            </>
          )}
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

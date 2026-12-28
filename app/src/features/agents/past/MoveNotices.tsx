import { useState } from "react";
import { create } from "zustand";
import type { RpcClient } from "../../../rpc/client";
import type { ChatConversation, MovedToTerminal } from "../../../rpc/gen/rpc";
import { Button } from "../../../ui";
import { contentText } from "../chat/content";
import { partsOf, storedParts, useParts, wasDeleted } from "../chat/parts/parts";
import { dropUploads, uploadsOf } from "../chat/parts/upload";
import { codeOf, HIDDEN } from "../chat/unseen";
import { checkedDrafts } from "../detail/draftStorage";
import {
  appendLast,
  checkedDraft,
  composingDrafts,
  draftStored,
  type MoveCopy,
  sameMove,
  useDrafts,
} from "../detail/drafts";
import { writing as locked } from "../detail/writing";
import { checkQuotes } from "../quotes/checkQuotes";
import { canChange, instructionOf, type Quote } from "../quotes/quote";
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
  backup?: MoveCopy,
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
  const missing = new Set(withdrawn.flatMap((row) => (row.type === "text" ? (row.images ?? []) : [])));
  // The user may have picked more files while the move was awaiting its reply.
  const saved = await locked(() => {
    const state = checkedDrafts();
    if (
      !state ||
      wasDeleted(task.id) ||
      composingDrafts.has(task.id) ||
      (backup && !sameMove(state.moves?.[task.id], backup))
    )
      return state;
    const before = checkedDraft(task.id, state);
    if (before === undefined) return;
    useParts.getState().change(task.id, ({ quotes, images, pending }) => {
      for (const { id } of [...images, ...pending]) missing.add(id);
      const current = quotes.map((q) => {
        if (!canChange(q.source) || q.changed === "changed") return q;
        // A quote added during the read has no comparison. Keep the latest comment in either case.
        const seen = checked.find((row) => row.id === q.id && row.hash === q.hash);
        return { ...q, changed: seen ? seen.changed : ("unknown" as const) };
      });
      const words = instructionOf([before, text].filter(Boolean).join("\n\n"), current, "terminal");
      if (words !== before) useDrafts.getState().set(task.id, words, state, backup);
      return { images: [], pending: [], quotes: quotes.length && !draftStored(task.id, words) ? quotes : [] };
    });
    return state;
  });
  // Reading again can recover a missing notice, never permission to overwrite a draft.
  const writing = moreWriting(task.id, saved ?? checkedDrafts());
  const extra = writing.texts.join("\n\n");
  for (const id of writing.images) missing.add(id);
  const left = storedParts(task.id) ?? partsOf(task.id);
  for (const { id } of [...left.images, ...left.pending]) missing.add(id);
  const files = uploadsOf(task.id).filter((row) => !missing.has(row.image)).length;
  dropUploads([task.id]);
  const images = missing.size;
  if (text || permission || extra || images || files)
    useMoves.setState(({ notices }) => ({
      notices: [...notices, { id: task.id, text, permission, extra, images, files }],
    }));
}

function quoteText(quotes: Quote[]) {
  const current = quotes.map((q) => (canChange(q.source) && !q.changed ? { ...q, changed: "unknown" as const } : q));
  return instructionOf("", current, "terminal");
}

/** Once the task is closed there is no terminal composer to recover into. */
function ClosedQuotes({ id, quotes }: { id: string; quotes: Quote[] }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const text = quoteText(quotes);
  const dismiss = () => {
    // Another window can add or edit a quote while the clipboard is busy.
    const seen = new Set(quotes.map((q) => JSON.stringify(q)));
    const unseen = (q: Quote) => !seen.has(JSON.stringify(q));
    void locked(() => {
      useParts.getState().change(id, (now) => ({ ...now, quotes: now.quotes.filter(unseen) }), true);
      if (!partsOf(id).quotes.every(unseen)) setProblem("남은 인용을 지우지 못했습니다.");
    });
  };
  const copy = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await navigator.clipboard.writeText(text);
      dismiss();
    } catch {
      setProblem("글을 복사하지 못했습니다. 인용은 그대로 두었습니다.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <div role="group" aria-label="남은 인용" className={s.recovery}>
      <p>터미널로 옮길 때 남은 인용입니다.</p>
      <pre>{text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
      <Button size="sm" disabled={busy} onClick={() => void copy()}>
        복사
      </Button>
      <Button size="sm" disabled={busy} onClick={dismiss}>
        남은 인용 지우기
      </Button>
      {problem && <p role="alert">{problem}</p>}
    </div>
  );
}

/** A move can have committed even though its reply never reached this window. */
export function RecoverQuotes({ id, closed }: { id: string; closed: boolean }) {
  const quotes = useParts((state) => state.parts[id]?.quotes);
  const [failed, setFailed] = useState(false);
  if (!quotes?.length) return null;
  if (closed) return <ClosedQuotes id={id} quotes={quotes} />;
  const recover = () => {
    void locked(() => {
      useParts.getState().change(
        id,
        (now) => {
          if (!now.quotes.length) return now;
          const saved = checkedDrafts();
          const before = saved && checkedDraft(id, saved);
          if (before === undefined || composingDrafts.has(id)) return now;
          const words = appendLast(before, quoteText(now.quotes));
          useDrafts.getState().set(id, words, saved);
          if (!draftStored(id, words)) return now;
          return { ...now, quotes: [] };
        },
        true,
      );
      setFailed(!!partsOf(id).quotes.length);
    });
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

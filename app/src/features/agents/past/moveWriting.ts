import { replaceEqualDeep } from "@tanstack/react-query";
import { useCallback, useRef, useSyncExternalStore } from "react";
import { create } from "zustand";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { contentText } from "../chat/content";
import { partsOf, useParts } from "../chat/parts/parts";
import { subscribeParts } from "../chat/parts/status";
import { uploadsOf } from "../chat/parts/upload";
import { isEdited, useQueueEdits } from "../chat/queueEditing";
import { returns, subscribeSubmissions } from "../chat/submission";
import { activeAttempts } from "../chat/submitAttempts";
import { checkedDrafts, type Stored } from "../detail/draftStorage";
import { storedEdits, useDrafts, useSending } from "../detail/drafts";
import { usePendingQuotes } from "../quotes/addQuote";

export const useQueueVisit = create<{ request?: { task: string } }>(() => ({}));

export function reservations(chat: ChatConversation) {
  const rows = chat.queue.items.filter((r) => r.state === "queued");
  return {
    versions: rows.map(({ id, version }): [string, number] => [id, version]),
    text: rows.map(({ content }) => contentText(content)).join("\n\n"),
  };
}

function changed(task: string, saved?: Stored) {
  return [useQueueEdits.getState().edits[task], saved?.edits?.[task], ...(saved?.alternatives?.[task] ?? [])].filter(
    (edit) => !!edit && isEdited(edit),
  );
}

/** Picks not yet inserted have no masked text to carry across. */
export function attachmentProblem(task: string) {
  const picks = uploadsOf(task);
  if (useParts.getState().conflicts[task]) return "첨부 내용이 바뀌었습니다. 어느 창의 변경을 쓸지 먼저 선택하세요.";
  if (useSending.getState().keys[task] || activeAttempts().some((row) => row.task === task))
    return "지시를 보낸 뒤에 옮길 수 있습니다.";
  if (usePendingQuotes.getState()[task] || picks.some((p) => p.quoting)) return "비밀을 확인한 뒤에 옮길 수 있습니다.";
  if (picks.some((p) => p.text !== undefined)) return "파일을 [글로 넣기]로 넣거나 빼고 옮기세요.";
  if (partsOf(task).pending.length) return "그림을 올린 뒤에 옮길 수 있습니다.";
  if (picks.length) return "파일을 다 읽거나 빼고 옮기세요.";
}
export function useAttachmentProblem(task: string, open: boolean) {
  usePendingQuotes((state) => state[task]);
  const sending = useSending((state) => state.keys[task]);
  return useSyncExternalStore(subscribeParts, () => (open || sending ? attachmentProblem(task) : undefined));
}

/** Always reread at the press. A popout's storage event may be behind it. */
export function writingProblem(chat: ChatConversation) {
  if (chat.queue.items.some((i) => i.state === "refused"))
    return "거절된 지시를 [초안으로 되돌리기]로 옮긴 뒤에 계속하세요.";
  if (chat.queue.items.some((i) => i.state === "unknown")) return "지시가 전달됐는지 확인한 뒤에 옮길 수 있습니다.";
  if (returns(chat.id).some((entry) => !chat.queue.items.some((i) => i.id === entry.instruction)))
    return "예약 목록에서 지시를 초안으로 옮길지 정한 뒤에 옮길 수 있습니다.";
  const saved = checkedDrafts();
  if (!saved) return "저장한 초안을 확인하지 못했습니다. 저장 공간을 확인한 뒤 다시 시도하세요.";
  if (changed(chat.id, saved).length) return "전송 예약 수정을 마친 뒤에 옮길 수 있습니다.";
}

export function visitQueue(task: string) {
  const remote = storedEdits()[task];
  const here = useQueueEdits.getState().edits[task];
  if (remote && isEdited(remote) && (!here || !isEdited(here))) {
    useQueueEdits.setState(({ edits }) => ({ edits: { ...edits, [task]: remote } }));
  }
  useQueueVisit.setState({ request: { task } });
}

/** An edit or a recovery question can arrive between the last check and the reply. */
export function moreWriting(task: string, saved?: Stored) {
  const edits = changed(task, saved);
  const texts = edits.flatMap((edit) => (edit ? [edit.text] : []));
  const back = returns(task);
  return {
    texts: [...new Set([...texts, ...back.map((entry) => entry.text)])],
    images: [...edits, ...back].flatMap((entry) => entry?.images ?? []),
  };
}

/** A peer can begin an edit that has no editor in this window, even after the terminal opened. */
export function useMoreWriting(task: string) {
  const held = useRef<ReturnType<typeof moreWriting>>(undefined);
  const subscribe = useCallback(
    (run: () => void) => {
      const edits = useQueueEdits.subscribe(run);
      const submissions = subscribeSubmissions(run);
      const drafts = useDrafts.subscribe((next, before) => {
        // A receipt may become visible again when its text leaves this draft.
        if (next.text[task] !== before.text[task] || next.alternatives[task] !== before.alternatives[task]) run();
      });
      return () => {
        edits();
        submissions();
        drafts();
      };
    },
    [task],
  );
  return useSyncExternalStore(subscribe, () => {
    held.current = replaceEqualDeep(held.current, moreWriting(task, checkedDrafts()));
    return held.current;
  });
}

import { type ComponentProps, type SyntheticEvent, useCallback, useLayoutEffect, useRef } from "react";
import { flushSync } from "react-dom";
import { create } from "zustand";
import { ConfirmDialog, Dialog } from "../ui";
import { DialogInputGuard } from "../ui/Dialog";

type Kind = "워크플로" | "자동 실행" | "공동 작업 공간" | "외부 에이전트 연결" | "외부 에이전트 메시지";
type Review = { kinds: Kind[]; answer(discard: boolean): void };

const useReview = create<{ request?: Review }>(() => ({}));
const useFrozen = create<{ owner?: AbortSignal }>(() => ({}));
const drafts = new Map<symbol, Kind>();
const pending = new Set<symbol>();
let revision = Symbol();
let approved: symbol | undefined;

// The draft is only a React dependency. No name, text, address or credential
// enters the registry, review, native acknowledgement or any persistent store.
export function useEditorDraft(kind: Kind, draft: object | string | undefined) {
  useLayoutEffect(() => {
    if (!draft) return;
    const token = Symbol();
    drafts.set(token, kind);
    revision = Symbol();
    return () => {
      drafts.delete(token);
      revision = Symbol();
    };
  }, [kind, draft]);
}

// Cover the whole operation, even when its original editor unmounts.
export function beginEditorOperation() {
  if (useFrozen.getState().owner) return;
  const token = Symbol();
  pending.add(token);
  return () => {
    pending.delete(token);
  };
}

function blockFrozen(event: SyntheticEvent) {
  if (!useFrozen.getState().owner) return;
  event.preventDefault();
  event.stopPropagation();
}

export function EditorDialog(props: ComponentProps<typeof Dialog>) {
  const frozen = useFrozen((s) => !!s.owner);
  const composing = useRef<{ release(): void; ended: boolean } | null>(null);
  const finish = useCallback(() => {
    composing.current?.release();
    composing.current = null;
  }, []);
  useLayoutEffect(() => finish, [finish]);
  return (
    <DialogInputGuard.Provider
      value={{
        inert: frozen,
        onClickCapture: blockFrozen,
        onChangeCapture(event) {
          blockFrozen(event);
          if (composing.current?.ended) finish();
        },
        onCompositionStartCapture() {
          finish();
          const release = beginEditorOperation();
          if (release) composing.current = { release, ended: false };
        },
        onCompositionEndCapture() {
          const own = composing.current;
          if (!own) return;
          // WebView2 can send the final input after compositionend.
          own.ended = true;
          setTimeout(() => {
            if (composing.current === own) finish();
          }, 0);
        },
      }}
    >
      <Dialog {...props} />
    </DialogInputGuard.Provider>
  );
}

export function editorsReady() {
  return !!useFrozen.getState().owner && !pending.size && approved === revision;
}

export function prepareEditorQuit(signal: AbortSignal, blocked: () => void): Promise<boolean> | undefined {
  const reviewed = revision;
  function freeze() {
    if (signal.aborted || pending.size || reviewed !== revision || useFrozen.getState().owner) return false;
    signal.addEventListener(
      "abort",
      () => {
        if (useFrozen.getState().owner !== signal) return;
        approved = undefined;
        useFrozen.setState({ owner: undefined });
      },
      { once: true },
    );
    approved = reviewed;
    flushSync(() => useFrozen.setState({ owner: signal }));
    return !signal.aborted && editorsReady();
  }
  function refuse() {
    if (!signal.aborted) blocked();
    return false;
  }
  if (signal.aborted || pending.size || useFrozen.getState().owner || useReview.getState().request)
    return Promise.resolve(refuse());
  if (!drafts.size) return freeze() ? undefined : Promise.resolve(refuse());
  return new Promise((resolve) => {
    const abort = () => answer(false);
    const answer = (discard: boolean) => {
      if (useReview.getState().request?.answer !== answer) return;
      signal.removeEventListener("abort", abort);
      const accepted = discard && (freeze() || refuse());
      useReview.setState({ request: undefined });
      resolve(accepted);
    };
    signal.addEventListener("abort", abort, { once: true });
    useReview.setState({ request: { kinds: [...new Set(drafts.values())], answer } });
  });
}

export function EditorQuitDialog() {
  const request = useReview((s) => s.request);
  if (!request) return null;
  return (
    <ConfirmDialog
      open
      title="저장하지 않은 입력이 있습니다"
      body={
        request.kinds.join(", ") + "에 작성한 내용이 있습니다. 종료하면 저장하거나 전송하지 않은 입력이 사라집니다."
      }
      confirmLabel="입력 버리고 종료"
      onCancel={() => request.answer(false)}
      onConfirm={() => request.answer(true)}
    />
  );
}

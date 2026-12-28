import type { DocKey } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button } from "../../ui";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { saveFailed } from "./saveLabel";
import { CLAIM_FAILED, READ_ONLY, READ_ONLY_REASONS } from "./whyLocked";

/** Read-only notes say why; one held by another window can be taken over ([여기로 가져오기] = `documents.take`). */
export function ReadOnlyBar({ docKey }: { docKey: DocKey }) {
  const doc = useDocuments((st) => Object.values(st.docs).find((d) => keyId(d.key) === keyId(docKey)));
  const lock = useDocuments((st) => doc && st.closingDocs[doc.id]);
  const closing = useDocuments((st) => st.windowClosing);
  if (!doc) return null;
  if (lock === "claimFailed") {
    const retry = () => {
      const docs = useDocuments.getState();
      if (!docs.windowClosing && docs.closingDocs[doc.id] === "claimFailed")
        docs.dispatch(doc.id, { type: "reconnected" });
    };
    return (
      <Banner
        tone="danger"
        actions={
          <Button size="sm" disabled={closing} onClick={retry}>
            다시 시도
          </Button>
        }
      >
        {CLAIM_FAILED}
      </Banner>
    );
  }
  if (doc.state !== "ReadOnly") return null;
  const reason = doc.readOnly?.reason;
  const takeable = reason === "leased_elsewhere";
  return (
    <Banner
      tone="info"
      actions={
        takeable && (
          <Button size="sm" disabled={closing || !!lock} onClick={() => useDocuments.getState().take(docKey)}>
            여기로 가져오기
          </Button>
        )
      }
    >
      {reason === "too_large" && doc.policy.kind === "code"
        ? "파일이 5 MiB를 넘어 읽기 전용으로 엽니다."
        : reason
          ? READ_ONLY_REASONS[reason]
          : READ_ONLY}
    </Banner>
  );
}

/** A claim that failed (outside the vault, missing scope, …) leaves the note loading; say why and offer a retry. */
export function OpenError({ docKey, onClose }: { docKey: DocKey; onClose?: () => void }) {
  const doc = useDocuments((st) => Object.values(st.docs).find((d) => keyId(d.key) === keyId(docKey)));
  if (!doc || doc.state !== "Loading" || !doc.error) return null;
  const message = messageText(doc.error);
  const retry = () => {
    const docs = useDocuments.getState();
    if (docs.windowClosing || docs.closingDocs[doc.id]) return;
    if (doc.awaitingJournal) {
      // Preserve the retry requirement across more than one failed device read.
      docs.dispatch(doc.id, { type: "reconnected" });
      return;
    }
    docs.close(docKey);
    docs.open(docKey, doc.policy);
  };
  return (
    <Banner
      tone="danger"
      actions={
        <>
          <Button size="sm" onClick={retry}>
            다시 시도
          </Button>
          {onClose && (
            <Button size="sm" variant="ghost" onClick={onClose}>
              닫기
            </Button>
          )}
        </>
      }
    >
      {message}
    </Banner>
  );
}

/**
 * A save the daemon refused (too large, …) while the header says "저장 실패": what happened and,
 * when the message has one, what to do. No retry button: the next edit (a note) or Ctrl+S (code)
 * saves again as usual.
 */
export function SaveError({ docKey }: { docKey: DocKey }) {
  const { state } = useRpcSession();
  const doc = useDocuments((st) => Object.values(st.docs).find((d) => keyId(d.key) === keyId(docKey)));
  if (!doc?.error || !saveFailed(doc, state === "ready")) return null;
  return <Banner tone="danger">{messageText(doc.error)}</Banner>;
}

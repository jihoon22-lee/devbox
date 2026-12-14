import { useMemo } from "react";
import type { DocKey } from "../../rpc/gen/rpc";
import { Banner, Button, DiffView, TextArea } from "../../ui";
import { type Doc, sameRev } from "../documents/machine";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { lineDiff } from "./lineDiff";
import s from "./notes.module.css";

/**
 * Conflict: the disk changed under unsaved edits. Shows disk → buffer and the three choices of
 * 01-design §8.4. [디스크 것] drops both journals so the draft never returns (AR-F13).
 */
export function CompareView({ docKey }: { docKey: DocKey }) {
  const doc = useDocuments((st) => Object.values(st.docs).find((d) => keyId(d.key) === keyId(docKey)));
  if (!doc || doc.state !== "Conflict") return null;
  return <Conflict key={doc.id} doc={doc} />;
}

function Conflict({ doc }: { doc: Doc }) {
  const docKey = doc.key;
  const { resolve, save } = useDocuments.getState();
  const merging = doc.mergeDraft;
  const setMerging = (draft?: Doc["mergeDraft"]) =>
    useDocuments.getState().dispatch(doc.id, { type: "mergeDraft", draft });
  const disk = doc.disk;
  const changed = merging && (!sameRev(merging.rev, doc.conflictRev) || merging.editSeq !== doc.editSeq);
  const diff = useMemo(() => (disk?.text != null ? lineDiff(disk.text, doc.text) : null), [doc.text, disk?.text]);
  const deleted = disk && disk.rev === null;
  return (
    <section className={s.panel} aria-label="충돌 비교">
      <Banner tone="warn">
        {deleted
          ? "편집하는 동안 디스크의 파일이 지워졌습니다. 내 것을 유지하면 다시 만듭니다."
          : "편집하는 동안 다른 곳에서 이 문서를 고쳤습니다. 덮어쓰지 않았습니다. 어느 쪽을 남길지 골라 주세요."}
      </Banner>
      {disk?.readOnly && (
        <Banner tone="warn">디스크의 내용을 읽을 수 없습니다. 내 내용을 저장하면 이 파일을 덮어씁니다.</Banner>
      )}
      {!disk && <p role="status">디스크 내용을 읽는 중입니다…</p>}
      {!merging ? (
        <>
          {diff && <DiffView file={diff} maxLines={2000} />}
          <div className={s.actions}>
            <Button variant="primary" onClick={() => resolve(docKey, "mine")}>
              내 것 유지
            </Button>
            <Button disabled={disk?.text == null} onClick={() => resolve(docKey, "disk")}>
              디스크 것
            </Button>
            <Button onClick={() => setMerging({ text: doc.text, rev: doc.conflictRev, editSeq: doc.editSeq })}>
              직접 병합
            </Button>
          </div>
        </>
      ) : (
        <>
          {changed && (
            <>
              <Banner tone="warn">병합하는 동안 문서가 바뀌었습니다. 새 변경을 확인한 뒤 저장하세요.</Banner>
              {diff && <DiffView file={diff} maxLines={2000} />}
              <Button
                disabled={!disk}
                onClick={() => setMerging({ ...merging, rev: doc.conflictRev, editSeq: doc.editSeq })}
              >
                새 변경 확인
              </Button>
            </>
          )}
          <TextArea
            aria-label="병합한 내용"
            className={s.merge}
            value={merging.text}
            onChange={(event) => setMerging({ ...merging, text: event.currentTarget.value })}
          />
          <div className={s.actions}>
            <Button
              variant="primary"
              disabled={changed || !disk}
              onClick={() => {
                if (useDocuments.getState().docs[doc.id] !== doc) return;
                resolve(docKey, "merged", merging.text);
                save(docKey);
              }}
            >
              병합한 내용 저장
            </Button>
            <Button onClick={() => setMerging()}>취소</Button>
          </div>
        </>
      )}
    </section>
  );
}

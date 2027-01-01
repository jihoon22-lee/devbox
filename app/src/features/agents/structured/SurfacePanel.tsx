import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { useTaskFiles } from "../chat/taskFiles";
import { shown } from "../chat/unseen";
import { confirmDraft, type DraftTarget, type Preview, previewDraft } from "./draft";
import type { StructuredResult } from "./model";
import { parseSurface } from "./parse";
import { openReference } from "./references";
import s from "./Surface.module.css";
import { type Reference, SurfaceView } from "./SurfaceView";
import { type Edit, type Edits, selectionText } from "./selection";

function PreviewText({ data }: { data: Preview }) {
  return (
    <section className={s.review} aria-label="초안 미리 보기">
      <h3>초안에 추가할 내용</h3>
      <p>
        {shown(data.title)} · {shown(data.profile)} · {shown(data.permission)}
      </p>
      <p className={s.muted}>
        {shown(data.target.workdir)} · 가린 곳 {data.count}개
      </p>
      <pre>{data.text}</pre>
      <p>아래 버튼을 누르면 편집 중인 글 뒤에 추가됩니다. 전송 전 대화에서 확인하세요.</p>
    </section>
  );
}

function Interactive({
  surface,
  source,
  writable,
  close,
  onEdit,
}: {
  surface: StructuredResult;
  source?: DraftTarget;
  writable: boolean;
  close: () => void;
  onEdit: () => void;
}) {
  const { client, state, restoring } = useRpcSession();
  const target = writable ? source : undefined;
  const [edits, setEdits] = useState<Edits>(() => new Map());
  const [review, setReview] = useState<{ data: Preview; selected: string }>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [leaving, setLeaving] = useState<Reference>();
  const working = useRef(false);
  const allowed = state === "ready" && !restoring;
  const token = useRef(0);
  const files = useTaskFiles();
  useLayoutEffect(
    () => () => {
      token.current += 1;
    },
    [],
  );
  const begin = () => {
    if (!allowed || composing() || working.current) return;
    const revision = ++token.current;
    working.current = true;
    setBusy(true);
    setError("");
    return () => revision === token.current;
  };
  const finish = (valid: () => boolean) => {
    if (!valid()) return;
    working.current = false;
    setBusy(false);
  };
  const change = (id: string, edit: Edit) => {
    if (working.current) return;
    onEdit();
    setEdits((now) => new Map(now).set(id, edit));
    setReview(undefined);
    setError("");
  };
  const preview = async (event?: string) => {
    if (!target) return;
    const selected = selectionText(surface.nodes, edits, event);
    if (!selected) return;
    const valid = begin();
    if (!valid) return;
    try {
      const data = await previewDraft(client, target, selected);
      if (valid()) setReview({ data, selected });
    } catch {
      if (valid()) setError("작업과 대화, 초안, 비밀 저장소 상태를 확인하세요. 선택한 내용은 64 KiB 이내여야 합니다.");
    } finally {
      finish(valid);
    }
  };
  const submit = async () => {
    if (!target || !review) return;
    const valid = begin();
    if (!valid) return;
    try {
      const result = await confirmDraft(client, review.data, review.selected, valid);
      if (!valid()) return;
      if (result === "added") {
        useToasts.getState().push({ tone: "info", title: "선택한 내용을 대화 초안에 추가했습니다." });
        close();
      } else {
        setReview(undefined);
        setError(
          result === "tooLong"
            ? "초안과 인용을 합쳐 64 KiB 이내로 줄이세요."
            : "작업이나 초안이 바뀌었거나 저장할 수 없습니다. 다시 확인하세요.",
        );
      }
    } catch {
      if (valid()) {
        setReview(undefined);
        setError("대화나 비밀 저장소가 바뀌었습니다. 다시 확인하세요.");
      }
    } finally {
      finish(valid);
    }
  };
  const navigate = async (ref: Reference) => {
    const valid = begin();
    if (!valid) return;
    try {
      const ok = await openReference(client, files, source, ref, valid);
      if (valid()) {
        if (ok) close();
        else setFailed(true);
      }
    } catch {
      if (valid()) setFailed(true);
    } finally {
      if (valid()) setLeaving(undefined);
      finish(valid);
    }
  };
  if (failed)
    return (
      <>
        <p role="status">참조한 대상을 확인할 수 없어 원문으로 표시합니다.</p>
        <pre>{surface.raw}</pre>
        <Button onClick={() => setFailed(false)}>입력으로 돌아가기</Button>
      </>
    );
  if (leaving)
    return (
      <>
        <p role="alert">참조한 대상을 열면 이 화면에 입력한 내용이 사라집니다.</p>
        <p>{shown(leaving.value)}</p>
        <div className={s.actions}>
          <Button disabled={busy} onClick={() => setLeaving(undefined)}>
            입력으로 돌아가기
          </Button>
          <Button variant="danger" disabled={!allowed || busy} onClick={() => void navigate(leaving)}>
            입력 버리고 이동
          </Button>
        </div>
      </>
    );
  return (
    <>
      <p className={s.muted}>에이전트가 작성한 결과입니다. 검사 상태와 권한은 Devbox에서 따로 확인하세요.</p>
      {target ? (
        <p className={s.muted}>수정하거나 포함한 입력만 초안에 담습니다. 비밀 값은 입력하지 마세요.</p>
      ) : (
        <p className={s.muted}>보기 전용입니다. 대화에 값을 전달하지 않습니다.</p>
      )}
      {target && review ? (
        <PreviewText data={review.data} />
      ) : (
        <fieldset className={s.group} disabled={busy || !allowed}>
          <SurfaceView
            surface={surface}
            edits={edits}
            change={change}
            preview={target ? (name) => void preview(name) : undefined}
            navigate={allowed ? (ref) => (edits.size ? setLeaving(ref) : void navigate(ref)) : undefined}
          />
        </fieldset>
      )}
      {error && (
        <p role="alert" className={s.error}>
          {error}
        </p>
      )}
      {!allowed && <p role="status">재연결 후 최신 상태를 확인하고 다시 시도하세요.</p>}
      {busy && <p role="status">선택한 항목 확인 중…</p>}
      {target && (
        <div className={s.actions}>
          {review ? (
            <>
              <Button disabled={busy} onClick={() => setReview(undefined)}>
                입력으로 돌아가기
              </Button>
              <Button disabled={!allowed || busy} variant="primary" onClick={() => void submit()}>
                {review.data.before ? "기존 초안 뒤에 추가" : "대화 초안에 추가"}
              </Button>
            </>
          ) : (
            <Button
              disabled={!allowed || busy || ![...edits.values()].some((e) => e.include)}
              onClick={() => void preview()}
            >
              선택한 값 미리 보기
            </Button>
          )}
        </div>
      )}
      <details>
        <summary>원문 보기</summary>
        <pre>{surface.raw}</pre>
      </details>
    </>
  );
}

export function SurfacePanel({
  raw,
  source,
  writable,
  close,
}: {
  raw: string;
  source?: DraftTarget;
  writable: boolean;
  close: () => void;
}) {
  const surface = useMemo(() => parseSurface(raw), [raw]);
  const [dirty, setDirty] = useState(false);
  const [exiting, setExiting] = useState(false);
  const leave = () => {
    if (composing()) return;
    if (dirty) setExiting(true);
    else close();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) leave();
      }}
      title="구조화된 결과"
      width={720}
      footer={
        exiting ? (
          <>
            <Button onClick={() => setExiting(false)}>계속 입력</Button>
            <Button variant="danger" onClick={close}>
              입력 버리고 닫기
            </Button>
          </>
        ) : (
          <Button onClick={leave}>닫기</Button>
        )
      }
    >
      <div className={s.stack}>
        {exiting && <p role="alert">닫으면 이 결과 화면에서 편집한 값을 잃습니다.</p>}
        <div hidden={exiting} className={exiting ? undefined : s.stack}>
          {surface ? (
            <Interactive
              surface={surface}
              source={source}
              writable={writable}
              close={close}
              onEdit={() => setDirty(true)}
            />
          ) : (
            <>
              <p role="status">지원하지 않는 형식이거나 내용이 불완전해 원문으로 표시합니다.</p>
              <pre>{raw}</pre>
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}

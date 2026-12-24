/** 요청 편집: URL 줄, 쿼리·헤더·쿠키·본문·인증 탭, 저장·새 요청으로 저장(Ctrl+S), 보내기(Ctrl+Enter). */
import { useState } from "react";
import { messageFor } from "../../../rpc/messages";
import { Banner, Button, ConfirmDialog, Tabs } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import s from "./Api.module.css";
import { AuthEditor } from "./AuthEditor";
import { BodyEditor } from "./BodyEditor";
import { useApiEditor } from "./editLock";
import type { RequestDraft, Row } from "./model/draft";
import { ParamTable } from "./ParamTable";
import { MaskedDialog, SaveAsNewDialog } from "./SaveDialogs";
import { writeWarning } from "./saveOutcome";
import { approveHttpAuthorization, authorizationHost } from "./sendAuthorization";
import { type ApiTab, isDirty, useApiTabs } from "./store";
import { UrlBar } from "./UrlBar";
import { useSave } from "./useSave";
import { useSend } from "./useSend";

const SECTIONS = [
  { id: "query", label: "쿼리" },
  { id: "headers", label: "헤더" },
  { id: "cookies", label: "쿠키" },
  { id: "body", label: "본문" },
  { id: "auth", label: "인증" },
] as const;
type Section = (typeof SECTIONS)[number]["id"];
const ROWS = { query: "쿼리", headers: "헤더", cookies: "쿠키" } as const;
const ROW_ERRORS: Record<string, keyof typeof ROWS> = {
  "api.invalid_header": "headers",
  "api.invalid_cookie": "cookies",
};

function rowErrors(tab: ApiTab, list: keyof typeof ROWS): Record<number, string> {
  const failure = tab.failure;
  if (!failure || ROW_ERRORS[failure.code] !== list) return {};
  const index = (failure.detail as { index?: unknown } | undefined)?.index;
  return typeof index === "number" ? { [index]: messageFor(failure.code as never, failure.detail).title } : {};
}

export function RequestEditor({ tab }: { tab: ApiTab }) {
  const editor = useApiEditor();
  // One pane shows every request, so each names its own tab.
  const [section, setSection] = useKept<Section>(`api.section:${tab.id}`, () =>
    tab.draft.bodyKind === "graphql" ? "body" : "query",
  );
  const [confirmReload, setConfirmReload] = useState<ApiTab>();
  const setDraft = (draft: RequestDraft) => useApiTabs.getState().setDraftById(tab.id, draft);
  const environment = useApiTabs((state) => state.environment);
  const save = useSave(tab);
  const canReload = tab.unconfirmed ? tab.unconfirmed.path === tab.path : tab.conflict;
  const sender = useSend();
  const send = () => void sender.send(tab.id);
  const rows = (list: keyof typeof ROWS) => (
    <ParamTable
      label={ROWS[list]}
      rows={tab.draft[list]}
      errors={rowErrors(tab, list)}
      onChange={(next: Row[]) => setDraft({ ...tab.draft, [list]: next })}
    />
  );
  return (
    <div
      {...editor}
      className={s.pane}
      onKeyDown={(event) => {
        if (!event.ctrlKey || event.altKey) return;
        if (event.key === "s" || event.key === "S") {
          event.preventDefault();
          if (event.shiftKey) save.saveAsNew();
          else save.save();
        } else if (event.key === "Enter") {
          event.preventDefault();
          send();
        }
      }}
    >
      <UrlBar
        method={tab.draft.method}
        url={tab.draft.url}
        sending={tab.sending === true}
        onMethod={(method) => setDraft({ ...tab.draft, method })}
        onUrl={(url) => setDraft({ ...tab.draft, url })}
        onSend={send}
        onCancel={() => sender.cancel(tab.id)}
      />
      <p className={s.muted}>
        환경: {environment?.name ?? "없음"}
        {environment?.unreviewed ? " · 검토 필요" : ""}
      </p>
      <div className={s.bar}>
        <Button size="sm" disabled={save.busy} onClick={save.save}>
          저장
        </Button>
        <Button size="sm" disabled={save.busy} onClick={save.saveAsNew}>
          새 요청으로 저장
        </Button>
      </div>
      {tab.authorization &&
        (() => {
          const auth = tab.authorization;
          const host = authorizationHost(auth.url);
          const body =
            auth.error ??
            (auth.opened
              ? "브라우저에서 승인을 마치면 이 요청이 이어집니다."
              : "이 요청은 브라우저 승인이 필요합니다. 승인 대상을 확인한 뒤 직접 승인하면 요청이 이어집니다.");
          return (
            <Banner
              tone={auth.error ? "danger" : "info"}
              actions={
                <Button disabled={auth.opening} onClick={() => void approveHttpAuthorization(tab.id, auth)}>
                  브라우저에서 승인
                </Button>
              }
            >
              <span>{body}</span>
              {host && <span> · 승인 대상: {host}</span>}
            </Banner>
          );
        })()}
      {!tab.reviewed && (
        <Banner tone="info">
          이 PC에서 아직 검토하지 않은 파일입니다. 비밀 참조·파일 경로를 확인한 뒤 저장하거나 보내면 검토로 기록합니다.
        </Banner>
      )}
      {(tab.notice || tab.unconfirmed) && (
        <Banner
          tone="warn"
          actions={
            canReload ? (
              <Button
                size="sm"
                disabled={save.busy}
                onClick={() => (isDirty(tab) ? setConfirmReload(tab) : void save.reload(tab))}
              >
                다시 읽기
              </Button>
            ) : undefined
          }
        >
          {tab.unconfirmed && <span>{writeWarning(tab.unconfirmed, tab.path)} </span>}
          {tab.conflict && !tab.unconfirmed ? `${tab.notice} 다시 읽으면 고친 내용은 사라집니다.` : tab.notice}
        </Banner>
      )}
      <Tabs
        label="요청 설정"
        items={SECTIONS.map((item) => ({ id: item.id, label: item.label }))}
        active={section}
        onSelect={(id) => setSection(id as Section)}
      />
      {section === "query" && rows("query")}
      {section === "headers" && rows("headers")}
      {section === "cookies" && rows("cookies")}
      {section === "body" && <BodyEditor draft={tab.draft} onChange={setDraft} />}
      {section === "auth" && <AuthEditor draft={tab.draft} onChange={setDraft} />}
      <SaveAsNewDialog
        open={save.askName}
        name={save.name}
        listing={save.listing}
        error={save.nameError}
        onNameChange={save.changeName}
        onCancel={save.cancelName}
        onSave={(name) => void save.confirmName(name)}
      />
      <ConfirmDialog
        open={save.pendingReview}
        title="검토하고 저장할까요?"
        body="이 PC에서 검토하지 않은 프로젝트 파일입니다. 저장하면 이 내용을 검토한 것으로 기록하고 실행기가 이 요청을 보냅니다."
        confirmLabel="검토하고 저장"
        tone="primary"
        onCancel={save.cancelReview}
        onConfirm={save.confirmReview}
      />
      <ConfirmDialog
        open={tab.askSendReview === true}
        title="검토하고 보낼까요?"
        body="이 PC에서 검토하지 않았거나 비밀 재검토 표시가 있는 파일입니다. 비밀 참조·파일 경로·TLS 경로를 확인했으면 검토로 기록하고 보냅니다."
        confirmLabel="검토하고 보내기"
        tone="primary"
        onCancel={() => sender.dismissReview(tab.id)}
        onConfirm={() => void sender.confirmReview(tab.id)}
      />
      <ConfirmDialog
        open={!!confirmReload}
        title="파일을 다시 읽을까요?"
        body="저장하지 않은 변경은 사라지고 파일의 지금 내용으로 바뀝니다."
        confirmLabel="다시 읽기"
        onCancel={() => setConfirmReload(undefined)}
        onConfirm={() => {
          setConfirmReload(undefined);
          if (confirmReload) void save.reload(confirmReload);
        }}
      />
      <MaskedDialog
        count={save.pending ? save.pending.masked.length : null}
        onCancel={save.cancelMask}
        onMask={save.maskAndSave}
        onMove={() => void save.moveAndSave()}
      />
    </div>
  );
}

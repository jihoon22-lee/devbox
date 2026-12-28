import { useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState } from "react";
import type { DefineResult, Definition, DefinitionList, RunOwner, Suggestion } from "../../rpc/gen/rpc";
import { messageFor, messageText } from "../../rpc/messages";
import { resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Banner, Button, Dialog, ErrorState } from "../../ui";
import s from "./DefineDialog.module.css";
import { ExecutionFields, Field, ScheduleFields } from "./DefineFields";
import { buildChecked, type DefinitionForm, initialDefinitionForm, upsertDefinition } from "./definition-form";
import { ownedBy } from "./owner";
import { SavedEffects } from "./SavedEffects";
import { ScheduleReview } from "./ScheduleReview";

export function DefineDialog({
  owner,
  projectLabel,
  definition,
  suggestion,
  onClose,
  onSaved,
}: {
  owner: RunOwner;
  projectLabel?: string;
  definition?: Definition;
  suggestion?: Suggestion;
  onClose: () => void;
  onSaved?: (result: DefineResult) => void;
}) {
  const formId = useId();
  const personal = owner.kind === "personal";
  const [form, setForm] = useState(() => initialDefinitionForm(definition, suggestion, personal));
  // The stored definition this window shows: what it opened with, then what each save left.
  const [stored, setStored] = useState(definition);
  const [editing, setEditing] = useState(Boolean(definition));
  const [identityLocked, setIdentityLocked] = useState(Boolean(definition));
  const [validation, setValidation] = useState("");
  const [savedNotice, setSavedNotice] = useState(false);
  const [reviewing, setReviewing] = useState<string>();
  const locked = useRef(false);
  const mutation = useRpcMutation("runtime.define");
  const listed = { ...ownedBy(owner), cursor: null };
  // Give early feedback on duplicates. The daemon checks the stored definition under the owner lock.
  const list = useRpcQuery("runtime.list", listed, { staleTime: 0 });
  const unchecked = !editing && !(list.isFetchedAfterMount && list.isSuccess);
  const qc = useQueryClient();
  const defs = list.data?.defs ?? []; // read in render: the dialog re-renders when the list arrives
  const queryKey = ["runtime.list", listed];
  const update = <K extends keyof DefinitionForm>(key: K, value: DefinitionForm[K]) => {
    mutation.reset();
    setValidation("");
    setSavedNotice(false);
    setForm((current) => ({ ...current, [key]: value }));
  };
  const save = () => {
    if (locked.current || unchecked) return;
    let def: ReturnType<typeof buildChecked>;
    try {
      def = buildChecked(form, editing, [...defs, ...(list.data?.shadowed ?? [])], personal);
    } catch (error) {
      setValidation(error instanceof Error ? error.message : "입력을 확인하세요.");
      return;
    }
    locked.current = true;
    setIdentityLocked(true);
    mutation.mutate(
      {
        ...ownedBy(owner),
        def,
        saveTo: form.saveTo,
        ...(personal ? stored && { expected: stored } : { expect: stored ? { existing: stored } : "absent" }),
      },
      {
        onSuccess: async (saved) => {
          // Mutation success commits identity even if the following list refresh fails.
          setEditing(true);
          setStored(saved.definition);
          const { def } = saved.definition;
          // The daemon keeps a personal folder with its links resolved.
          const folder = personal && def.kind !== "schedule" ? { cwd: def.cwd ?? "" } : {};
          setForm((current) => ({
            ...current,
            id: def.id,
            ...folder,
            ...(personal &&
              def.kind !== "schedule" && {
                env: current.env.map((row) => ({ ...row, value: def.env[row.key.trim()] ?? row.value })),
              }),
          }));
          setSavedNotice(true);
          await qc.cancelQueries({ queryKey });
          qc.setQueryData<DefinitionList>(queryKey, (old) => upsertDefinition(old, saved));
          void qc.invalidateQueries({ queryKey });
          onSaved?.(saved);
          // Saving alone runs nothing: the user goes on to confirm what the schedule does.
          if (personal && def.kind === "schedule") setReviewing(def.id);
        },
        onError: (err) => {
          if (!editing && !resultUncertain(err)) setIdentityLocked(false);
        },
        onSettled: () => {
          locked.current = false;
        },
      },
    );
  };
  if (reviewing !== undefined) return <ScheduleReview id={reviewing} onClose={onClose} />;
  const error = mutation.error ? messageFor(mutation.error.code, mutation.error.detail) : null;
  return (
    <Dialog
      open
      title={`${personal ? "개인 작업" : "작업"} ${editing ? "수정" : "추가"}`}
      width={660}
      footer={
        <>
          <Button disabled={mutation.isPending} onClick={onClose}>
            닫기
          </Button>
          <Button variant="primary" form={formId} type="submit" disabled={mutation.isPending || unchecked}>
            {mutation.isPending ? "저장 중…" : "저장"}
          </Button>
        </>
      }
      onOpenChange={(open) => {
        if (!open && !locked.current) onClose();
      }}
      description={
        personal ? "이 PC에만 저장하고, 고른 폴더에서 실행합니다." : "작업·서비스·예약의 실행 설정을 저장합니다."
      }
    >
      {projectLabel && <p>{projectLabel}</p>}
      {suggestion && (
        <p>
          자동 감지 제안: {suggestion.id} · {suggestion.from}
        </p>
      )}
      {savedNotice && <p role="status">저장했습니다.</p>}
      {savedNotice && personal && stored && list.data && (
        <SavedEffects opened={definition} saved={stored} list={list.data} />
      )}
      {savedNotice &&
        !personal &&
        form.saveTo === "thisPc" &&
        defs.some(({ def, source }) => def.id === form.id && source === "projectFile") && (
          <Banner tone="info">같은 이름의 프로젝트 파일 정의가 우선합니다. 이 PC 정의는 저장되어 있습니다.</Banner>
        )}
      {unchecked && !list.error && <p role="status">실행 목록을 불러오는 중…</p>}
      {list.error && unchecked && (
        <Banner
          tone="danger"
          actions={
            <Button onClick={() => void list.refetch()} disabled={list.isFetching}>
              다시 시도
            </Button>
          }
        >
          실행 목록을 불러오지 못했습니다. {messageText(list.error.code, list.error.detail, list.error.diagnosticId)}
        </Banner>
      )}
      {list.error && !unchecked && (
        <Banner
          tone="danger"
          actions={
            <Button onClick={() => void list.refetch()} disabled={list.isFetching}>
              다시 불러오기
            </Button>
          }
        >
          실행 목록을 불러오지 못했습니다. 저장한 작업은 수정 모드로 유지됩니다.
        </Banner>
      )}
      {error && <ErrorState title={error.title} action={error.action} diagnosticId={mutation.error?.diagnosticId} />}
      {validation && <Banner tone="danger">{validation}</Banner>}
      <form
        id={formId}
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <fieldset className={s.form} disabled={mutation.isPending}>
          <Field label="작업 이름 (식별자)">
            <input
              value={form.id}
              readOnly={identityLocked}
              onChange={(event) => update("id", event.target.value)}
              required
            />
          </Field>
          <Field label="종류">
            <select
              value={form.kind}
              disabled={identityLocked}
              onChange={(event) => update("kind", event.target.value as DefinitionForm["kind"])}
            >
              <option value="task">작업</option>
              <option value="service">서비스</option>
              <option value="schedule">예약</option>
            </select>
          </Field>
          {form.kind === "schedule" ? (
            <ScheduleFields form={form} update={update} definitions={list.data?.defs ?? []} />
          ) : (
            <ExecutionFields form={form} update={update} personal={personal} disabled={mutation.isPending} />
          )}
          {!personal && (
            <Field label="저장 위치">
              <select
                value={form.saveTo}
                onChange={(event) => update("saveTo", event.target.value as DefinitionForm["saveTo"])}
              >
                <option value="thisPc">이 PC에만</option>
                <option value="project">프로젝트 파일에 저장</option>
              </select>
            </Field>
          )}
        </fieldset>
      </form>
    </Dialog>
  );
}

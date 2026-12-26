import { useId, useRef, useState } from "react";
import type { PairPlace, Rights, ToolProfile } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, ConfirmDialog, Dialog, Select } from "../../../ui";
import { FolderDialog } from "../../folders/FolderDialog";
import { useOptionalProjectData } from "../../projects/ProjectData";
import { absoluteFolder, FolderProblem } from "../../terminal/newTerminal";
import s from "../Agents.module.css";
import { numbered, shown } from "../chat/unseen";
import { toolLabel } from "../model";
import { gone } from "../start/choices";
import { StartSettings } from "../start/StartSettings";
import { stepText, wider, workersText } from "./delegationText";
import { nameFor, overlaps, type PairDraft, problemOf, sameTarget, stepsFor } from "./pairs";

export interface Parent {
  id?: string;
  profile: string;
  projectId: string | null;
  baseBranch: string;
  folder?: string;
  step: Rights;
}

export function PairForm({
  parent,
  profiles,
  original,
  rechecking,
  names,
  onConfirm,
  onClose,
}: {
  parent: Parent;
  profiles: ToolProfile[];
  original?: PairDraft;
  rechecking: boolean;
  names: string[];
  onConfirm(pair: PairDraft): void;
  onClose(): void;
}) {
  const uid = useId();
  const client = useRpc();
  const projects = useOptionalProjectData()?.data?.items;
  const projectName = (id: string) => shown(projects?.find((p) => p.id === id)?.name ?? id);
  const [initial] = useState<PairDraft>(
    () =>
      original ?? {
        name: nameFor(toolLabel(profiles, parent.profile), names),
        profile: parent.profile,
        settings: {},
        place: parent.projectId
          ? { kind: "project", projectId: parent.projectId, baseBranch: parent.baseBranch }
          : { kind: "folder", path: parent.folder ?? "" },
        shared: false,
        confirm: false,
      },
  );
  const [pair, setPair] = useState(initial);
  const [discard, setDiscard] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const chooseButton = useRef<HTMLButtonElement>(null);
  const tools = profiles.filter((p) => p.hooks !== "none" || p.acp?.length);
  const { name, profile, settings, place } = pair;
  const tool = tools.find((p) => p.id === profile);
  const capability = useRpcQuery("agents.capabilities", { profile, fresh: true }, { enabled: !!tool, staleTime: 0 });
  const support = capability.isError ? undefined : capability.data;
  const permission =
    support?.state === "ready" ? support.permissions.find((p) => p.value === settings.permission) : undefined;
  const step = stepsFor(support, settings.permission)?.child;
  const path = place.kind === "folder" ? place.path : "";
  const workers = useRpcQuery(
    "agents.folder_workers",
    { path, ...(parent.id && { id: parent.id }) },
    { enabled: !!path, staleTime: 0 },
  );
  const sharing = !!path && !!step && step !== "reads";
  const resolved =
    original?.problem === "shared" && original.place.kind === "folder" && original.place.path === path
      ? original.resolved
      : undefined;
  const same = sharing && (!!resolved || overlaps(path, parent.folder));
  const wrongProject = place.kind === "project" && place.projectId !== parent.projectId;
  const duplicate = names.includes(name.trim());
  const problem = problemOf(pair, parent.step, support);
  const invalidName = !name.trim() || [...name].length > 60 || /[\p{Cc}\p{Zl}\p{Zp}]/u.test(name);
  const blocked =
    wrongProject ||
    duplicate ||
    invalidName ||
    !tool ||
    capability.isFetching ||
    !!problem ||
    !!gone(settings, support) ||
    (place.kind === "folder" && !path) ||
    (same && !pair.shared) ||
    (sharing && workers.isFetching);
  const changePlace = (next: PairPlace) => setPair({ ...pair, place: next, shared: false });
  const close = () => (pair === initial ? onClose() : setDiscard(true));
  const confirm = () => {
    if (blocked || !permission) return;
    // A new profile may hide the sharing checkbox. A rename must still keep the old confirmation.
    const trimmed = name.trim();
    if (
      original &&
      sameTarget(pair, original) &&
      (!rechecking || (trimmed !== original.name && !original.mustConfirm))
    ) {
      onConfirm({ ...original, name: trimmed });
      return;
    }
    onConfirm({
      ...pair,
      name: trimmed,
      shared: sharing && pair.shared,
      confirm: true,
      problem: undefined,
      resolved: undefined,
      mustConfirm: undefined,
      recheck: undefined,
      label: permission.label,
      note: permission.note,
      step,
      others: parent.id ? workers.data : undefined,
    });
  };
  const submit = async (value: string) => {
    try {
      const folder = await absoluteFolder(client, value);
      changePlace({ kind: "folder", path: folder });
      setChoosing(false);
      requestAnimationFrame(() => chooseButton.current?.focus());
    } catch (error) {
      return error instanceof FolderProblem ? error.message : "폴더를 확인하지 못했습니다. 다시 시도해 주세요.";
    }
  };
  const pi = tool?.hooks === "pi" && parent.step !== "all";
  return (
    <>
      <Dialog
        open
        title={rechecking ? "다시 확인" : original ? "대상 고치기" : "대상 추가"}
        width={580}
        onOpenChange={(open) => !open && close()}
        footer={
          <>
            <Button onClick={close}>취소</Button>
            <Button variant="primary" disabled={blocked} onClick={confirm}>
              확인
            </Button>
          </>
        }
      >
        <div className={s.form}>
          <div className={s.field}>
            <label htmlFor={uid}>도구</label>
            <Select
              id={uid}
              label="도구"
              className={s.control}
              value={profile}
              options={tools.map((p) => ({ value: p.id, label: shown(p.label) }))}
              onChange={(id) => {
                const automatic = name === nameFor(toolLabel(profiles, profile), names);
                setPair({
                  ...pair,
                  profile: id,
                  name: automatic ? nameFor(toolLabel(profiles, id), names) : name,
                  settings: {},
                  shared: false,
                });
              }}
            />
          </div>
          <StartSettings
            parent={parent.step}
            tool={tool?.hooks ?? profile}
            support={support}
            choice={settings}
            disabled={support?.state !== "ready"}
            onChoose={(patch) =>
              setPair({
                ...pair,
                settings: { ...settings, ...patch },
                shared: "permission" in patch ? false : pair.shared,
              })
            }
          />
          <div role="status" className={s.said}>
            {(!tool || capability.isError || (support && support.state !== "ready")) && (
              <p>이 도구로 대화할 수 없습니다. 다른 도구를 선택하세요.</p>
            )}
            {support?.state === "ready" && !support.permissions.length && <p>지금 선택할 수 있는 권한이 없습니다.</p>}
            {pi ? (
              <p>Pi는 묻지 않고 실행하므로 [모두 허용]인 대화에서만 맡길 수 있습니다.</p>
            ) : (
              problem === "wider" && <p>{wider}</p>
            )}
            {permission && !step && <p>이 권한을 지금은 쓸 수 없습니다</p>}
            {step && <p>{stepText[step]}</p>}
            {permission && <p>{permission.note}</p>}
          </div>
          <fieldset className={s.places}>
            <legend>위치</legend>
            <div className={s.choices}>
              <label className={s.check}>
                <input
                  type="radio"
                  name={uid}
                  disabled={!parent.projectId}
                  checked={place.kind === "project" && !wrongProject}
                  onChange={() =>
                    parent.projectId &&
                    changePlace({ kind: "project", projectId: parent.projectId, baseBranch: parent.baseBranch })
                  }
                />
                프로젝트의 새 작업 폴더{parent.projectId && " · " + projectName(parent.projectId)}
              </label>
              <label className={s.check}>
                <input
                  type="radio"
                  name={uid}
                  disabled={!parent.folder}
                  checked={!!path && path === parent.folder}
                  onChange={() => parent.folder && changePlace({ kind: "folder", path: parent.folder })}
                />
                이 대화의 폴더
              </label>
              <Button size="sm" ref={chooseButton} onClick={() => setChoosing(true)}>
                다른 폴더…
              </Button>
            </div>
            {!parent.folder && <p className={s.muted}>이 대화의 폴더는 시작한 뒤에 선택할 수 있습니다</p>}
            {place.kind === "project" ? (
              <>
                {wrongProject && (
                  <p role="alert">
                    현재 대상의 프로젝트는 {projectName(place.projectId)}입니다. 위치를 다시 선택하세요.
                  </p>
                )}
                <label className={s.field}>
                  기준 브랜치
                  <input
                    disabled={wrongProject}
                    value={place.baseBranch}
                    placeholder="기준 브랜치를 입력하세요"
                    required
                    onChange={(e) => changePlace({ ...place, baseBranch: e.target.value })}
                  />
                </label>
                <p>커밋하지 않은 변경은 들어 있지 않습니다.</p>
              </>
            ) : (
              <p className={s.said}>{path ? numbered(path) : "다른 폴더를 선택하세요."}</p>
            )}
            {sharing && (
              <>
                <label className={s.check}>
                  <input
                    type="checkbox"
                    checked={pair.shared}
                    onChange={(e) => setPair({ ...pair, shared: e.target.checked })}
                  />
                  이 폴더에서 다른 작업이 함께 파일을 바꿀 수 있습니다
                </label>
                {resolved && <p className={s.said}>실제 폴더 · {numbered(resolved)}</p>}
                {same && <p>이 대화도 이 폴더에서 작업합니다.</p>}
                {!!workers.data?.length && (
                  <p role="status" className={s.said}>
                    {workersText(workers.data)}
                  </p>
                )}
                {workers.error && <p role="alert">{messageText(workers.error.code, workers.error.detail)}</p>}
              </>
            )}
          </fieldset>
          <label className={s.field}>
            이름
            <input value={name} onChange={(e) => setPair({ ...pair, name: e.target.value })} />
          </label>
          {duplicate && <p role="alert">이미 쓰는 이름입니다. 다른 이름을 입력하세요.</p>}
          {invalidName && (
            <p role="alert">이름을 1자에서 60자 사이로 입력하세요. 제어 문자와 줄바꿈은 쓸 수 없습니다.</p>
          )}
        </div>
      </Dialog>
      {choosing && (
        <FolderDialog
          title="폴더 선택"
          confirmLabel="선택"
          initial={path || parent.folder || "~"}
          onSubmit={submit}
          onClose={() => setChoosing(false)}
        />
      )}
      {discard && (
        <ConfirmDialog
          open
          title="변경을 버릴까요?"
          body="이 대상에 입력한 내용이 사라집니다."
          confirmLabel="버리기"
          onConfirm={onClose}
          onCancel={() => setDiscard(false)}
        />
      )}
    </>
  );
}

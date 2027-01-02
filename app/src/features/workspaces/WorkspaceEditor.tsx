import { useState } from "react";
import type {
  AgentTask,
  Project,
  ToolProfile,
  Workspace,
  WorkspaceAssignment,
  WorkspaceDraft,
  WorkspaceMember,
  WorkspaceStatus,
  WorkspaceStep,
} from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useEditorDraft } from "../../shell/editorQuit";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { useDeleted } from "../agents/history/deleted";
import { stateLabel } from "../agents/model";
import { visibleTrustText as show } from "../projects/visibleTrustText";
import { draftOf, matches, modeLabel, preparing, type Row, restored, rows, statusLabel, validation } from "./model";
import s from "./Workspace.module.css";

function MemberFields({
  member,
  prior,
  row,
  project,
  profiles,
  tasks,
  change,
  remove,
}: {
  member: WorkspaceAssignment;
  prior?: WorkspaceMember;
  row?: Row;
  project?: Project;
  profiles: ToolProfile[];
  tasks: AgentTask[];
  change(member: WorkspaceAssignment): void;
  remove(): void;
}) {
  const name = show(project?.name ?? member.projectId);
  const pending = prior?.issue === "unconfirmed" || prior?.issue === "readying";
  const starting = preparing(row);
  const receipt = restored(row);
  const locked = !!member.task || pending || starting;
  const options = tasks.filter((task) => matches(task, member));
  return (
    <section className={s.card}>
      <div className={s.line}>
        <h3>{name}</h3>
        <Button size="sm" aria-label={name + " 멤버 제거"} onClick={remove}>
          멤버 제거
        </Button>
      </div>
      <small>{project ? show(project.path) : "등록된 프로젝트를 찾지 못했습니다."}</small>
      <label>
        역할
        <input
          aria-label={name + " 역할"}
          value={member.role}
          onChange={(e) => change({ ...member, role: e.target.value })}
        />
      </label>
      <label>
        기준 브랜치
        <input
          aria-label={name + " 기준 브랜치"}
          placeholder="main"
          disabled={locked}
          value={member.baseBranch}
          onChange={(e) => change({ ...member, baseBranch: e.target.value })}
        />
      </label>
      <label>
        도구 프로필
        <select
          aria-label={name + " 도구 프로필"}
          disabled={locked}
          value={member.profile}
          onChange={(e) => change({ ...member, profile: e.target.value })}
        >
          <option value="">도구 선택</option>
          {member.profile && !profiles.some((p) => p.id === member.profile) && (
            <option value={member.profile} disabled>
              {show(member.profile)} · 확인 불가
            </option>
          )}
          {profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {show(p.label)} · {show(p.id)}
            </option>
          ))}
        </select>
      </label>
      <label>
        실행 방식
        <select
          aria-label={name + " 실행 방식"}
          value={member.mode}
          disabled={locked}
          onChange={(e) => change({ ...member, mode: e.target.value === "chat" ? "chat" : "cli" })}
        >
          <option value="chat">대화</option>
          <option value="cli">터미널</option>
        </select>
      </label>
      {member.task ? (
        <div className={s.line}>
          <span>
            {member.task === prior?.task ? "연결한 작업" : "저장할 작업"} · {show(member.task)}
          </span>
          <Button
            size="sm"
            disabled={starting}
            aria-label={name + (prior?.task ? " 연결 해제" : " 선택 취소")}
            onClick={() => change({ ...member, task: null })}
          >
            {prior?.task ? "연결 해제" : "선택 취소"}
          </Button>
        </div>
      ) : receipt ? (
        <div className={s.stack}>
          <span>
            복원된 작업 · {show(receipt)} · {statusLabel(row?.check?.state ?? null)}
          </span>
          {row?.check?.workdir && <small>{show(row.check.workdir)}</small>}
          <Button
            size="sm"
            disabled={starting}
            aria-label={name + " 복원된 작업 연결 확정"}
            onClick={() => change({ ...member, task: receipt })}
          >
            복원된 작업 연결 확정
          </Button>
          <small>이 작업과의 연결을 저장하면 다음 편집에서 해제할 수 있습니다.</small>
        </div>
      ) : (
        <label>
          기존 작업
          <select
            aria-label={name + " 기존 작업"}
            disabled={starting}
            value=""
            onChange={(e) => change({ ...member, task: e.target.value || null })}
          >
            <option value="">연결 안 함</option>
            {options.map((task) => (
              <option key={task.id} value={task.id}>
                {show(task.title)} · {show(task.id)} · {stateLabel(task.state)} · {show(task.workdir)}
              </option>
            ))}
          </select>
        </label>
      )}
      {starting ? (
        <small>준비 중인 작업의 연결은 준비가 끝난 뒤 변경할 수 있습니다.</small>
      ) : (
        pending &&
        !receipt && (
          <small>이전 준비 요청을 확인 중입니다. 실제 작업을 확인한 뒤 연결하거나 멤버를 제거할 수 있습니다.</small>
        )
      )}
    </section>
  );
}

function Plan({ items, set }: { items: WorkspaceStep[]; set(items: WorkspaceStep[]): void }) {
  const [keys, assign] = useState(() => items.map(() => crypto.randomUUID()));
  const change = (at: number, step: WorkspaceStep) => set(items.map((old, i) => (i === at ? step : old)));
  return (
    <section className={s.plan}>
      <div className={s.line}>
        <h3>공동 계획 · {items.length} / 32</h3>
        <Button
          size="sm"
          disabled={items.length >= 32}
          onClick={() => {
            assign([...keys, crypto.randomUUID()]);
            set([...items, { text: "", done: false }]);
          }}
        >
          계획 추가
        </Button>
      </div>
      {items.map((item, index) => {
        const label = "계획 " + (index + 1);
        return (
          <div key={keys[index]} className={s.line}>
            <label className={s.line}>
              <input
                aria-label={label + " 완료"}
                type="checkbox"
                checked={item.done}
                onChange={(e) => change(index, { ...item, done: e.target.checked })}
              />
              완료
            </label>
            <textarea
              rows={2}
              aria-label={label}
              value={item.text}
              onChange={(e) => change(index, { ...item, text: e.target.value })}
            />
            <Button
              size="sm"
              aria-label={label + " 삭제"}
              onClick={() => {
                assign(keys.filter((_, i) => i !== index));
                set(items.filter((_, i) => i !== index));
              }}
            >
              삭제
            </Button>
          </div>
        );
      })}
    </section>
  );
}

function Summary({ draft, prior, projects }: { draft: WorkspaceDraft; prior: Workspace | null; projects: Project[] }) {
  const title = (id: string) => show(projects.find((p) => p.id === id)?.name ?? id);
  const detached = prior?.members.filter(
    (m) => !draft.members.some((next) => next.projectId === m.projectId && (!m.task || next.task === m.task)),
  );
  return (
    <div className={s.stack}>
      <h3>
        {show(draft.name)} · 프로젝트 {draft.members.length}개 · 계획 {draft.plan.length}개
      </h3>
      <p>공간 설정과 연결만 저장합니다. 도구를 시작하지 않으며 작업과 브랜치, 작업 폴더는 그대로 남습니다.</p>
      {detached?.map((m) => (
        <p key={m.projectId} className={s.warn}>
          {title(m.projectId)} ·{!draft.members.some((next) => next.projectId === m.projectId) && " 멤버 제거"}
          {m.task && <> 작업 {show(m.task)} 연결 해제</>}
          {m.issue === "unconfirmed" && " · 생성 여부를 확인하지 못한 작업이 있을 수 있습니다."}
        </p>
      ))}
      {draft.members.map((m) => (
        <div key={m.projectId} className={s.card}>
          <strong>
            {title(m.projectId)} · {show(m.role)}
          </strong>
          <small>{show(projects.find((p) => p.id === m.projectId)?.path ?? m.projectId)}</small>
          <span>
            기준 {show(m.baseBranch)} · {show(m.profile)} · {modeLabel(m.mode)}
          </span>
          <span>{m.task ? "기존 작업 연결 · " + show(m.task) : "연결할 작업 없음"}</span>
        </div>
      ))}
    </div>
  );
}

export function WorkspaceEditor({
  prior,
  current,
  ready,
  busy,
  changed,
  save,
}: {
  prior: Workspace | null;
  current?: WorkspaceStatus;
  ready: boolean;
  busy: boolean;
  changed: boolean;
  save(draft: WorkspaceDraft): void;
}) {
  const [initial] = useState(() => draftOf(prior));
  const [draft, set] = useState(initial);
  const modified = draft !== initial && JSON.stringify(draft) !== JSON.stringify(initial);
  useEditorDraft("공동 작업 공간", modified ? draft : undefined);
  const { client, generation } = useRpcSession();
  const [target, pick] = useState("");
  const [confirm, ask] = useState<string>();
  const projectList = useRpcQuery("projects.list", {}, { refetchOnMount: "always" });
  const tools = useRpcQuery("agents.profiles", {}, { refetchOnMount: "always" });
  const taskList = useRpcQuery("agents.list", { includeClosedHours: 24 });
  const deleted = useDeleted();
  useTopicInvalidation("projects.changed", [["projects.list", {}]]);
  useTopicInvalidation("agents.changed", [["agents.list", { includeClosedHours: 24 }]]);
  const projects = projectList.data?.items ?? [];
  const profiles = tools.data?.items ?? [];
  const tasks = (taskList.data?.items ?? []).filter((t) => !deleted.has(t.id));
  const members =
    current && prior && current.workspace.id === prior.id && current.workspace.version === prior.version
      ? rows(current).map((row) => (row.linked && deleted.has(row.linked) ? { ...row, linked: null } : row))
      : [];
  const rowOf = (id: string) => members.find((row) => row.member.projectId === id);
  const available = projects.filter((p) => !draft.members.some((m) => m.projectId === p.id) && !preparing(rowOf(p.id)));
  const selected = available.find((p) => p.id === target);
  const addedLinks = draft.members.filter(
    (m) => m.task && !prior?.members.some((p) => p.projectId === m.projectId && p.task === m.task),
  );
  const manual = addedLinks.filter((m) => {
    const row = rowOf(m.projectId);
    return (
      !row ||
      restored(row) !== m.task ||
      m.baseBranch !== row.member.baseBranch ||
      m.profile !== row.member.profile ||
      m.mode !== row.member.mode
    );
  });
  const changedPreparing = draft.members.some((m) => {
    const row = rowOf(m.projectId);
    return preparing(row) && row?.member.task !== m.task;
  });
  const missing =
    addedLinks.some((m) => !!m.task && deleted.has(m.task)) ||
    manual.some((m) => !tasks.some((t) => t.id === m.task && matches(t, m)));
  const error = validation(draft);
  const canSave =
    ready &&
    !busy &&
    !changed &&
    !error &&
    !missing &&
    !changedPreparing &&
    !projectList.isFetching &&
    !tools.isFetching &&
    !projectList.error &&
    !tools.error &&
    (!manual.length || (!taskList.isFetching && !taskList.error));
  const snapshot = JSON.stringify([
    client.welcomeCount,
    generation,
    current?.expect,
    draft,
    projectList.data?.rev,
    profiles.map((p) => [p.id, p.label]),
    addedLinks.map((m) => tasks.find((t) => t.id === m.task)?.workdir),
  ]);
  return (
    <div className={s.stack}>
      <h2>{prior ? "공간 편집" : "새 공동 작업 공간"}</h2>
      {changed && (
        <p role="alert">다른 창에서 공간을 변경하거나 삭제했습니다. 입력을 확인하고 편집을 취소한 뒤 다시 여세요.</p>
      )}
      <fieldset disabled={busy} className={s.fields}>
        <label>
          공간 이름
          <input value={draft.name} onChange={(e) => set({ ...draft, name: e.target.value })} />
        </label>
        <Plan items={draft.plan} set={(plan) => set({ ...draft, plan })} />
        <div className={s.line}>
          <h3>멤버 · {draft.members.length} / 12</h3>
          <select aria-label="추가할 프로젝트" value={selected?.id ?? ""} onChange={(e) => pick(e.target.value)}>
            <option value="">프로젝트 선택</option>
            {available.map((p) => (
              <option key={p.id} value={p.id}>
                {show(p.name)} · {show(p.path)}
              </option>
            ))}
          </select>
          <Button
            disabled={!selected || draft.members.length >= 12}
            onClick={() => {
              if (!selected) return;
              set({
                ...draft,
                members: [
                  ...draft.members,
                  { projectId: selected.id, role: "", baseBranch: "", profile: "", mode: "chat", task: null },
                ],
              });
              pick("");
            }}
          >
            멤버 추가
          </Button>
        </div>
        <small>
          기존 작업은 소유 프로젝트와 기준 브랜치, 도구 프로필, 실행 방식이 일치하는 열린 작업에서 고릅니다. 복원된
          작업은 종료 후에도 연결을 확정할 수 있습니다.
        </small>
        {changedPreparing && (
          <p role="alert">준비 중인 작업의 연결을 바꿀 수 없습니다. 준비가 끝난 뒤 다시 확인하세요.</p>
        )}
        {taskList.error && <p role="alert">기존 작업을 읽지 못했습니다.</p>}
        {missing && <p role="alert">선택한 작업이 달라졌습니다. 연결을 다시 확인하세요.</p>}
        {(projectList.error || tools.error) && <p role="alert">프로젝트나 도구 프로필을 읽지 못했습니다.</p>}
        <div className={s.grid}>
          {draft.members.map((m) => (
            <MemberFields
              key={m.projectId}
              member={m}
              prior={prior?.members.find((item) => item.projectId === m.projectId)}
              row={rowOf(m.projectId)}
              project={projects.find((p) => p.id === m.projectId)}
              profiles={profiles}
              tasks={tasks}
              change={(next) =>
                set({ ...draft, members: draft.members.map((item) => (item.projectId === m.projectId ? next : item)) })
              }
              remove={() => set({ ...draft, members: draft.members.filter((item) => item.projectId !== m.projectId) })}
            />
          ))}
        </div>
      </fieldset>
      {error && <p role="status">{error}</p>}
      <Button
        variant="primary"
        disabled={!canSave}
        onClick={() => {
          if (!composing()) ask(snapshot);
        }}
      >
        저장 내용 확인
      </Button>
      {confirm && (
        <Dialog
          open
          title="공간 저장 확인"
          width={660}
          onOpenChange={(open) => {
            if (!open) ask(undefined);
          }}
          footer={
            <>
              <Button onClick={() => ask(undefined)}>돌아가기</Button>
              <Button
                variant="primary"
                disabled={!canSave || confirm !== snapshot}
                onClick={() => {
                  if (!composing() && canSave && confirm === snapshot) {
                    ask(undefined);
                    save(draft);
                  }
                }}
              >
                확인하고 저장
              </Button>
            </>
          }
        >
          {(!ready || changed || confirm !== snapshot) && (
            <p role="alert">저장할 대상이 바뀌었습니다. 돌아가서 다시 확인하세요.</p>
          )}
          <Summary draft={draft} prior={prior} projects={projects} />
        </Dialog>
      )}
    </div>
  );
}

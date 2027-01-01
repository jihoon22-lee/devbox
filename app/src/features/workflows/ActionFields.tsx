import type { WorkflowAction, WorkflowStep, WorkflowWhen } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useDeleted } from "../agents/history/deleted";
import { ownerProject, stateLabel } from "../agents/model";
import { resultLabel } from "../runs/runPresentation";
import { agentTest } from "./graph";
import { show, stepName, time } from "./model";
import s from "./Workflow.module.css";

type Choice = { id: string; label: string };
function SelectTarget({
  name,
  choices,
  value,
  set,
  pending,
  failed,
}: {
  name: string;
  choices: Choice[];
  value: string;
  set(id: string): void;
  pending: boolean;
  failed: boolean;
}) {
  const missing = value && !choices.some((choice) => choice.id === value);
  return (
    <div className={s.group}>
      <label>
        {name}
        <select aria-label={name} value={value} onChange={(e) => set(e.target.value)}>
          <option value="">{pending ? "읽는 중…" : choices.length ? "선택하세요" : "선택 가능한 항목 없음"}</option>
          {missing && <option value={value}>확인 필요 · {show(value)}</option>}
          {choices.map((choice) => (
            <option key={choice.id} value={choice.id}>
              {choice.label}
            </option>
          ))}
        </select>
      </label>
      {failed && <small role="alert">{name} 목록을 읽지 못했습니다.</small>}
      {!pending && !failed && missing && (
        <small className={s.notice}>이전에 선택한 항목이 목록에 없습니다. 대상을 다시 확인하세요.</small>
      )}
    </div>
  );
}

function ProjectField({ id, set }: { id: string; set(id: string): void }) {
  const projects = useRpcQuery("projects.list", {}, { refetchOnMount: "always" });
  useTopicInvalidation("projects.changed", [["projects.list", {}]]);
  return (
    <SelectTarget
      name="프로젝트"
      choices={(projects.data?.items ?? []).map((p) => ({ id: p.id, label: show(p.name) + " · " + show(p.path) }))}
      value={id}
      set={set}
      pending={projects.isPending}
      failed={projects.isError}
    />
  );
}

function AgentFields({
  action,
  set,
}: {
  action: Extract<WorkflowAction, { type: "agent" }>;
  set(a: WorkflowAction): void;
}) {
  const tools = useRpcQuery("agents.profiles", {}, { refetchOnMount: "always" });
  const choices = (tools.data?.items ?? []).filter((p) => p.hooks !== "none" || p.acp?.length);
  return (
    <>
      <ProjectField id={action.projectId} set={(projectId) => set({ ...action, projectId })} />
      <SelectTarget
        name="대화 도구"
        choices={choices.map((p) => ({ id: p.id, label: show(p.label) + " · " + show(p.id) }))}
        value={action.profile}
        set={(profile) => set({ ...action, profile })}
        pending={tools.isPending}
        failed={tools.isError}
      />
      <label>
        작업 위치
        <select
          aria-label="작업 위치"
          value={action.baseBranch === null ? "project" : "worktree"}
          onChange={(e) => set({ ...action, baseBranch: e.target.value === "project" ? null : "" })}
        >
          <option value="project">등록된 프로젝트 폴더</option>
          <option value="worktree">별도 작업 폴더 만들기</option>
        </select>
      </label>
      {action.baseBranch !== null ? (
        <label>
          기준 브랜치
          <input value={action.baseBranch} onChange={(e) => set({ ...action, baseBranch: e.target.value })} />
        </label>
      ) : (
        <small>프로젝트 폴더의 현재 파일을 함께 씁니다. 나란히 수정하려면 별도 작업 폴더를 선택하세요.</small>
      )}
    </>
  );
}

function CheckFields({
  action,
  steps,
  path,
  set,
}: {
  action: Extract<WorkflowAction, { type: "check" }>;
  steps: WorkflowStep[];
  path: Map<string, WorkflowWhen>;
  set(a: WorkflowAction): void;
}) {
  const { projectId, agentStep, definition } = action;
  const params = { projectId, cursor: null };
  const query = useRpcQuery("runtime.list", params, { enabled: !!projectId && !agentStep, refetchOnMount: "always" });
  useTopicInvalidation("runtime.changed", [["runtime.list", params]], (e) => !agentStep && e.projectId === projectId);
  const candidates = steps.filter((s) => s.action.type === "agent" && path.get(s.id) === "success");
  const known = candidates.find((s) => s.id === agentStep);
  const choices = (query.data?.defs ?? [])
    .filter(({ def }) => def.kind === "task" && def.id !== agentTest)
    .map(({ def, source }) => ({
      id: def.id,
      label: show(def.id) + " · " + (source === "projectFile" ? "프로젝트 파일" : "이 PC"),
    }));
  return (
    <>
      <label>
        검사 위치
        <select
          aria-label="검사 위치"
          value={agentStep ?? ""}
          onChange={(e) => {
            const id = e.target.value;
            const source = candidates.find((s) => s.id === id)?.action;
            if (!id) set({ ...action, agentStep: null, definition: "" });
            else if (source?.type === "agent")
              set({ ...action, projectId: source.projectId, agentStep: id, definition: agentTest });
          }}
        >
          <option value="">프로젝트에 등록된 작업</option>
          {!known && agentStep && <option value={agentStep}>앞 단계 확인 필요 · {show(agentStep)}</option>}
          {candidates.map((item) => (
            <option key={item.id} value={item.id}>
              {stepName(steps, item.id)} · {agentTest}
            </option>
          ))}
        </select>
      </label>
      {agentStep ? (
        <small>
          성공한 에이전트 작업의 폴더에서 {agentTest}를 사용합니다. 프로젝트 ·{" "}
          {show(projectId) || "앞 단계에서 선택하세요."}
        </small>
      ) : (
        <>
          <ProjectField id={projectId} set={(projectId) => set({ ...action, projectId, definition: "" })} />
          {projectId && (
            <SelectTarget
              name="검사할 작업"
              value={definition}
              set={(definition) => set({ ...action, definition })}
              choices={choices}
              pending={query.isPending}
              failed={query.isError}
            />
          )}
          <small>
            등록된 작업만 선택할 수 있습니다. 에이전트 작업에서 검사하려면 앞 단계 조건을 성공으로 설정하세요.
          </small>
          {query.data?.trust === "approval_required" && (
            <small className={s.notice}>프로젝트 파일을 검토한 후 사용할 수 있습니다.</small>
          )}
        </>
      )}
    </>
  );
}

function TaskField({ task, follow, set }: { task: string; follow: boolean; set(id: string): void }) {
  const params = { includeClosedHours: 24 };
  const query = useRpcQuery("agents.list", params, { refetchOnMount: "always" });
  useTopicInvalidation("agents.changed", [["agents.list", params]]);
  const removed = useDeleted();
  // Mirror chat::workflow::eligible. Observation can refer to a finished chat,
  // but sending needs a live, idle actor. The daemon binds the instruction.
  const tasks = (query.data?.items ?? []).filter(
    (t) =>
      !removed.has(t.id) &&
      ownerProject(t) &&
      t.mode === "chat" &&
      !t.imported &&
      !t.wasChat &&
      !t.delegatedBy &&
      (!follow ||
        (t.state === "idle" &&
          !t.toolExited &&
          t.closedMs === null &&
          t.chat?.process === "on" &&
          !t.chat.unknown &&
          !t.chat.waiting)),
  );
  return (
    <>
      <SelectTarget
        name={follow ? "이어서 지시할 대화" : "기다릴 에이전트 작업"}
        value={task}
        set={set}
        choices={tasks.map((t) => ({
          id: t.id,
          label: [show(t.title), stateLabel(t.state), show(t.workdir), show(t.id)].join(" · "),
        }))}
        pending={query.isPending}
        failed={query.isError}
      />
      {follow && (
        <small>다음 지시를 기다리는 프로젝트 대화만 고를 수 있습니다. 전송 전에 대상과 권한을 다시 확인합니다.</small>
      )}
    </>
  );
}

function WaitFields({
  action,
  set,
}: {
  action: Extract<WorkflowAction, { type: "wait" }>;
  set(a: WorkflowAction): void;
}) {
  const { type, id } = action.target;
  const params = { projectId: null, limit: 100 };
  const query = useRpcQuery("runtime.runs", params, { enabled: type === "run", refetchOnMount: "always" });
  useTopicInvalidation("runtime.changed", [["runtime.runs", params]], () => type === "run");
  const update = (id: string) => set({ type: "wait", target: { type, id } });
  return (
    <>
      <label>
        기다릴 대상
        <select
          aria-label="기다릴 대상"
          value={type}
          onChange={(e) => set({ type: "wait", target: { type: e.target.value === "task" ? "task" : "run", id: "" } })}
        >
          <option value="task">에이전트 작업</option>
          <option value="run">실행</option>
        </select>
      </label>
      {type === "task" ? (
        <TaskField task={id} set={update} follow={false} />
      ) : (
        <SelectTarget
          name="최근 실행"
          value={id}
          set={update}
          choices={(query.data?.items ?? []).map((run) => ({
            id: run.id,
            label: [show(run.defId), resultLabel(run), time(run.startedMs), show(run.id)].join(" · "),
          }))}
          pending={query.isPending}
          failed={query.isError}
        />
      )}
      <label>
        {type === "task" ? "작업 ID" : "실행 ID"}
        <input value={id} onChange={(e) => update(e.target.value)} />
      </label>
      <small>
        {type === "task" ? "해당 대화에서 확인한 지시의 결과를 기다립니다." : "선택한 실행의 결과를 기다립니다."} 목록에
        없는 대상은 ID를 입력하세요. 새 작업은 시작하지 않습니다.
      </small>
    </>
  );
}

export function ActionFields({
  action: a,
  steps,
  path,
  set,
}: {
  action: WorkflowAction;
  steps: WorkflowStep[];
  path: Map<string, WorkflowWhen>;
  set(action: WorkflowAction): void;
}) {
  return (
    <>
      {a.type === "agent" && <AgentFields action={a} set={set} />}
      {a.type === "check" && <CheckFields action={a} steps={steps} path={path} set={set} />}
      {a.type === "followUp" && <TaskField task={a.task} follow set={(task) => set({ ...a, task })} />}
      {a.type === "wait" && <WaitFields action={a} set={set} />}
      {a.type === "confirm" && (
        <label>
          확인 질문
          <textarea rows={3} value={a.question} onChange={(e) => set({ ...a, question: e.target.value })} />
        </label>
      )}
      {a.type === "parallel" && (
        <p>이 단계에 성공 조건으로 연결한 단계들을 함께 준비합니다. 승인한 작업과 검사는 한 번에 둘까지 진행합니다.</p>
      )}
      {a.type === "record" && (
        <p>선택한 결과로 노트 초안만 만듭니다. 노트에 직접 붙여 넣기 전에는 저장되지 않습니다.</p>
      )}
      {"instruction" in a && (
        <>
          <label>
            고정 지시
            <textarea rows={5} value={a.instruction} onChange={(e) => set({ ...a, instruction: e.target.value })} />
          </label>
          <small>저장한 지시를 사용합니다. 대화의 초안은 읽거나 보내지 않습니다. 비밀 값과 / 명령은 넣지 마세요.</small>
        </>
      )}
    </>
  );
}

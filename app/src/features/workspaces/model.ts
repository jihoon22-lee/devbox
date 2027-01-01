import { RpcError } from "../../rpc/client";
import type {
  AgentTask,
  Workspace,
  WorkspaceAssignment,
  WorkspaceCheck,
  WorkspaceDraft,
  WorkspaceIssue,
  WorkspaceMember,
  WorkspaceMode,
  WorkspaceStatus,
} from "../../rpc/gen/rpc";
import { resultUncertain } from "../../rpc/mutationAttempt";
import { ownerProject, stateLabel } from "../agents/model";

export const issues: Record<WorkspaceIssue, string> = {
  missing: "프로젝트나 연결한 작업을 찾을 수 없습니다.",
  moved: "등록한 프로젝트의 위치가 바뀌었습니다.",
  untrusted: "프로젝트 명령이나 폴더의 도구 설정에 대한 승인을 확인할 수 없습니다.",
  base: "기준 브랜치와 커밋을 확인할 수 없습니다.",
  profile: "지정한 도구 프로필을 찾을 수 없습니다.",
  disabled: "이 도구나 실행 방식은 사용할 수 없습니다.",
  mismatch: "기존 작업의 소유 프로젝트, 도구 또는 기준이 다릅니다.",
  changed: "준비할 내용이 달라졌습니다. 다시 확인하세요.",
  unconfirmed: "작업 생성 여부를 확인하지 못했습니다. 작업 목록에서 먼저 확인하고 기존 작업을 연결하세요.",
  readying: "작업 폴더와 도구를 준비하고 있습니다.",
  rejected: "준비 요청이 거절됐습니다.",
  failed: "준비하지 못했습니다.",
};
export function problem(error: unknown) {
  if (resultUncertain(error))
    return "응답을 받지 못했습니다. 새 요청을 보내기 전에 공간과 작업 목록을 다시 확인하세요.";
  if (error instanceof RpcError) {
    switch (error.code) {
      case "workspaces.changed":
        return "공간이나 실행 대상이 바뀌었습니다. 다시 확인하세요.";
      case "workspaces.not_found":
        return "공간을 찾을 수 없습니다. 목록을 다시 확인하세요.";
      case "workspaces.busy":
        return "다른 요청을 처리하고 있습니다. 잠시 뒤 다시 확인하세요.";
      case "workspaces.invalid_input":
        return "공간 이름, 계획, 프로젝트와 기준 브랜치를 확인하세요.";
      case "workspaces.not_ready":
        return "선택한 프로젝트를 아직 준비할 수 없습니다. 상태를 다시 확인하세요.";
      case "workspaces.unsafe_member":
        return "소유 프로젝트와 작업 폴더를 확인할 수 없습니다.";
      case "workspaces.limit":
        return "작업 공간이나 항목 수 제한을 넘었습니다.";
    }
  }
  return "공동 작업 공간의 상태를 확인할 수 없습니다. 연결을 확인한 뒤 다시 시도하세요.";
}

export const modeLabel = (mode: WorkspaceMode) => (mode === "chat" ? "대화" : "터미널");
export function statusLabel(state: string | null) {
  switch (state) {
    case "preparing":
    case "running":
    case "waiting":
    case "idle":
    case "failed":
    case "review":
    case "closed":
      return stateLabel(state);
    default:
      return "상태 확인 불가";
  }
}

export function matches(task: AgentTask, member: WorkspaceAssignment) {
  return (
    task.state !== "closed" &&
    ownerProject(task) === member.projectId &&
    task.mode === member.mode &&
    task.profile === member.profile &&
    task.baseBranch === member.baseBranch
  );
}

export function eligible(member: WorkspaceMember, check?: WorkspaceCheck) {
  if (
    !check ||
    member.projectId !== check.projectId ||
    member.task ||
    check.task ||
    check.state ||
    !check.name ||
    !check.configDigest ||
    !check.baseOid ||
    !check.path ||
    !check.command
  )
    return false;
  return [check.issue, member.issue].every((issue) => !issue || issue === "failed" || issue === "rejected");
}

export function rows(status: WorkspaceStatus) {
  return status.workspace.members.map((member) => {
    const check = status.members.find((item) => item.projectId === member.projectId);
    const issue = check ? check.issue : member.issue;
    const linked =
      check?.task &&
      (!member.task || member.task === check.task) &&
      issue !== "mismatch" &&
      issue !== "unconfirmed" &&
      issue !== "missing"
        ? check.task
        : null;
    return { member, check, issue, linked, name: check?.name ?? member.projectId };
  });
}
export type Row = ReturnType<typeof rows>[number];

export function preparing(row?: Row) {
  return row?.check?.state === "preparing" || row?.issue === "readying";
}

export function restored(row?: Row) {
  return row && !row.member.task && row.member.issue === "unconfirmed" && row.member.request ? row.linked : null;
}

const bytes = (text: string) => new TextEncoder().encode(text).byteLength;
function invalid(value: string, limit: number, multiline = false) {
  const plain = multiline ? value.replaceAll(/[\n\r\t]/g, "") : value;
  return !value.trim() || /\p{Cc}/u.test(plain) || bytes(value) > limit;
}
export function validation(draft: WorkspaceDraft) {
  if (invalid(draft.name, 128)) return "공간 이름을 128바이트 이내로 적어 주세요.";
  if (!draft.members.length || draft.members.length > 12) return "프로젝트를 1~12개 선택하세요.";
  if (new Set(draft.members.map((m) => m.projectId)).size !== draft.members.length)
    return "같은 프로젝트를 두 번 선택할 수 없습니다.";
  for (const member of draft.members) {
    if (invalid(member.role, 128)) return "프로젝트마다 역할을 128바이트 이내로 적어 주세요.";
    if (invalid(member.projectId, 256) || invalid(member.profile, 256))
      return "등록한 프로젝트와 도구 프로필을 선택하세요.";
    if (invalid(member.baseBranch, 256)) return "기준 브랜치를 256바이트 이내로 적어 주세요.";
    if (member.task !== null && invalid(member.task, 128)) return "연결할 작업을 확인하세요.";
  }
  if (draft.plan.length > 32 || draft.plan.some((step) => invalid(step.text, 1024, true)))
    return "계획은 32개까지, 한 항목에 1,024바이트 이내로 적어 주세요.";
}

export function draftOf(workspace: Workspace | null): WorkspaceDraft {
  if (!workspace) return { id: crypto.randomUUID(), expect: 0, name: "", members: [], plan: [] };
  const { id, name, plan, version, members } = workspace;
  return {
    id,
    name,
    plan,
    expect: version,
    members: members.map(({ projectId, role, baseBranch, profile, mode, task }) => ({
      projectId,
      role,
      baseBranch,
      profile,
      mode,
      task,
    })),
  };
}

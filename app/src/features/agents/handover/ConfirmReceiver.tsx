import { useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { AgentMode, AgentProfiles, Project, ProjectList, ToolProfile } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { composing } from "../../../workbench/input";
import { PROJECT_KEYS } from "../../projects/ProjectData";
import s from "../Agents.module.css";
import { numbered, shown } from "../chat/unseen";
import { INPUT_BYTES } from "../limits";
import { QUOTE_REFUSED } from "../quotes/addQuote";
import { claudeFiles } from "../quotes/quote";
import { settingsLine } from "../start/chatMode";
import type { useStartMode } from "../start/ModeField";
import type { StartDraft } from "../start/startDraft";
import { bytes, receiverKey, visibleText } from "./compose";

export const BLOCKED_RECEIVER = "이 프로필은 다른 폴더나 대화에서 시작할 수 있어 인계할 수 없습니다.";

export function BlockedReceivers({ profiles }: { profiles: ToolProfile[] }) {
  return (
    <p className={s.muted}>
      {profiles.map((tool) => shown(tool.label)).join(", ")} · {BLOCKED_RECEIVER}
    </p>
  );
}

export function FolderConsent({
  checked,
  disabled,
  choose,
}: {
  checked: boolean;
  disabled: boolean;
  choose(value: boolean): void;
}) {
  return (
    <div>
      <p>
        터미널에서 이 폴더의 도구 설정을 사용하려면 따로 허용해야 합니다. 폴더에 지정한 프로그램이나 명령이 실행될 수
        있습니다.
      </p>
      <label className={s.check}>
        <input
          type="checkbox"
          checked={checked}
          disabled={disabled}
          onChange={(event) => {
            if (!composing()) choose(event.target.checked);
          }}
        />
        이 폴더의 도구 설정 사용을 허용합니다
      </label>
    </div>
  );
}

export function maskFailure(error: unknown) {
  return error instanceof RpcError && error.code === "secrets_locked" ? QUOTE_REFUSED.locked : QUOTE_REFUSED.failed;
}

export function terminalTakesPrompt(profile: ToolProfile, kind: StartDraft["kind"]) {
  switch (profile.hooks) {
    case "omp":
    case "none":
      return profile.promptArg != null;
    case "antigravity":
      return kind === "worktree";
    case "synthetic":
      return false;
    default:
      return true;
  }
}

// Read only a literal first word. Never interpret shell expressions or display argument values.
export function program(profile: ToolProfile, mode: AgentMode) {
  if (mode === "chat" && profile.acp?.[0]) return shown(profile.acp[0]);
  const unknown = "실행 프로그램 확인 안 됨";
  if (/[\n\r$`|;&<>\\]/.test(profile.command)) return unknown;
  const assignment = /^[A-Za-z_][A-Za-z0-9_]*=(?:"[^"]*"|'[^']*'|[^ \t'"]*)[ \t]+/;
  let command = profile.command.replace(/^[ \t]+/, "");
  while (assignment.test(command)) command = command.replace(assignment, "");
  const word = /^(?:"([^"]+)"|'([^']+)'|([\p{L}\p{M}\p{N}\p{Cf}\p{Zl}\p{Zp}_.+~/-]+))(?=[ \t]|$)/u.exec(command);
  const path = word?.[1] ?? word?.[2] ?? word?.[3];
  return path && !/^(?:-|[A-Za-z_]\w*=)/.test(path) ? shown(path) : unknown;
}

// Shell substitution drops final line feeds. Pi and Antigravity have their own paste conventions.
function asDelivered(text: string, profile: ToolProfile | undefined, mode?: AgentMode) {
  if (mode !== "cli") return text;
  if (profile?.hooks === "antigravity") {
    const pasted = text.replace(/^\s*\n/, "").trimEnd();
    return pasted.endsWith("\\") ? pasted + " " : pasted;
  }
  const clean = text.replace(/\n+$/, "");
  return profile?.hooks === "pi" && clean.startsWith("@") ? " " + clean : clean;
}

export function useReceiver(
  draft: StartDraft,
  profile: ToolProfile | undefined,
  project: Project | undefined,
  way: ReturnType<typeof useStartMode>,
  update: (patch: Partial<StartDraft>) => void,
  refreshing: boolean,
  warning: boolean,
) {
  const session = useRpcSession();
  const { client, qc } = session;
  const [resolved, setResolved] = useState<{ project: Project; path: string }>();
  const projectPath =
    resolved && resolved.project.id === project?.id && resolved.project.path === project.path
      ? resolved.path
      : project?.path;
  const { mode, settings, support } = way;
  const folder = draft.kind === "directory" ? draft.path : draft.kind === "managed" ? "독립 폴더" : (projectPath ?? "");
  const protectedInput = !!(draft.handover || draft.context);
  const line = protectedInput && mode === "chat" ? settingsLine(settings ?? {}, support) : "";
  const key = protectedInput
    ? JSON.stringify([
        draft.context,
        receiverKey(draft, { mode, ...settings }, folder),
        draft.requestId,
        profile?.command,
        profile?.acp,
        profile?.promptArg,
        profile?.hooks,
        profile?.label,
        warning,
        line,
      ])
    : undefined;
  // New consent gets a new identity, even if the fields have returned to their old values.
  const [yes, setYes] = useState<{ key: string }>();
  if (yes !== undefined && yes.key !== key) setYes(undefined);
  const approved = useRef<typeof yes>(undefined);
  useLayoutEffect(() => {
    approved.current = yes;
    return () => {
      approved.current = undefined;
    };
  }, [yes]);
  const [allowed, allow] = useState<string>();
  if (allowed && allowed !== key) allow(undefined);
  const confirmed = !!key && key === allowed;
  const agreed = !!key && key === yes?.key;
  const matches = () => {
    if (
      (warning && !confirmed) ||
      !agreed ||
      approved.current !== yes ||
      composing() ||
      client.state !== "ready" ||
      session.restoring
    )
      return false;
    // A cache write can precede the next render. Structural sharing preserves unchanged profiles.
    const list = qc.getQueryState<AgentProfiles>(["agents.profiles", {}]);
    if (
      list?.fetchStatus !== "idle" ||
      list.status !== "success" ||
      list.data?.items.find((p) => p.id === draft.profile) !== profile ||
      list.data?.handoverBlocked?.includes(profile?.id ?? "") ||
      (mode === "cli" && !!list.data?.terminalFolderWarning?.includes(profile?.id ?? "")) !== warning
    )
      return false;
    if (project && (draft.kind === "project" || draft.kind === "worktree")) {
      const projects = qc.getQueryData<ProjectList>(PROJECT_KEYS[0]);
      if (projects?.items.find((p) => p.id === project.id)?.path !== project.path) return false;
    }
    return true;
  };
  const acceptPath = (path: string) => {
    if (!matches() || !project) return false;
    if (folder === path) return true;
    setResolved({ project, path });
    setMessage("프로젝트 경로가 바뀌었습니다. 위치를 다시 확인하세요.");
    return false;
  };
  const [checking, setChecking] = useState(false);
  const [message, setMessage] = useState("");
  const [failed, setFailed] = useState(false);
  // Even an unchanged request needs the current secret store after a lookup miss.
  const check = async () => {
    if (!matches()) return false;
    setChecking(true);
    setMessage("");
    setFailed(false);
    try {
      const answer = await client.call("secrets.mask", { text: draft.prompt });
      if (!matches()) return false;
      const prompt = asDelivered(visibleText(answer.text), profile, mode);
      if (prompt === draft.prompt) return true;
      update({ prompt });
      setMessage(
        answer.count
          ? "비밀 " + answer.count + "곳을 가렸습니다. 글을 다시 확인하세요."
          : "도구가 받을 글을 다시 확인하세요.",
      );
    } catch (error) {
      if (matches()) {
        setFailed(true);
        setMessage(maskFailure(error));
      }
    } finally {
      setChecking(false);
    }
    return false;
  };
  const tooLong = !!key && bytes(draft.prompt) > INPUT_BYTES;
  const summary =
    key && profile && mode
      ? [
          "받는 도구 " + shown(profile.label) + " (" + shown(profile.id) + ")",
          "실행 프로그램 " + program(profile, mode),
          mode === "chat" ? "대화" : "터미널",
          line,
          "위치 " +
            (draft.kind === "worktree" ? "작업 폴더 · " : draft.kind === "project" ? "프로젝트 · " : "") +
            numbered(folder),
          [...draft.prompt].length.toLocaleString("ko-KR") + "자",
        ]
          .filter(Boolean)
          .join(" · ")
      : "";
  return {
    agreed,
    warning,
    confirmed,
    allow: (value: boolean) => allow(value ? key : undefined),
    matches,
    acceptPath,
    refreshing,
    missing: !profile,
    empty: !draft.prompt.trim(),
    checking,
    check,
    message,
    failed,
    tooLong,
    summary,
    files: protectedInput && profile?.hooks === "claude" ? claudeFiles(draft.prompt) : undefined,
    choose: (value: boolean) => setYes(value && key ? { key } : undefined),
  };
}

export function ConfirmReceiver({
  receiver,
  disabled,
  offline,
}: {
  receiver: ReturnType<typeof useReceiver>;
  disabled: boolean;
  offline: boolean;
}) {
  const { summary, agreed, message, tooLong, checking } = receiver;
  const blocked = disabled || !summary || tooLong || receiver.refreshing;
  return (
    <div className={s.field}>
      <p className={s.said}>{summary}</p>
      {receiver.files && <p role="status">{receiver.files}</p>}
      {receiver.warning && <FolderConsent checked={receiver.confirmed} disabled={blocked} choose={receiver.allow} />}
      <label className={s.check}>
        <input
          type="checkbox"
          checked={agreed}
          aria-disabled={blocked || undefined}
          onChange={(event) => {
            if (!blocked && !composing()) receiver.choose(event.target.checked);
          }}
        />
        이 도구와 위치에 위의 글 전체를 보냅니다
      </label>
      {receiver.refreshing ? (
        <p role="status">도구 목록을 확인하는 중…</p>
      ) : (
        receiver.missing && <p role="alert">도구를 찾을 수 없습니다.</p>
      )}
      {receiver.empty && <p role="status">지시문을 입력하세요.</p>}
      {offline && <p role="status">연결된 뒤에 보낼 수 있습니다.</p>}
      {tooLong && <p role="alert">지시문은 64 KiB까지 보낼 수 있습니다.</p>}
      {checking && <p role="status">비밀이 있는지 확인하는 중…</p>}
      {message && <p role="alert">{message}</p>}
    </div>
  );
}

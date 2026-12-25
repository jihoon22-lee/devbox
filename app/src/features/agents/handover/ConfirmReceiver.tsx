import { useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { Project, ToolProfile } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { composing } from "../../../workbench/input";
import s from "../Agents.module.css";
import { numbered, shown } from "../chat/unseen";
import { INPUT_BYTES } from "../limits";
import { QUOTE_REFUSED } from "../quotes/addQuote";
import { settingsLine } from "../start/chatMode";
import type { useStartMode } from "../start/ModeField";
import type { StartDraft } from "../start/startDraft";
import { bytes, receiverKey, visibleText } from "./compose";

export function maskFailure(error: unknown) {
  return error instanceof RpcError && error.code === "secrets_locked" ? QUOTE_REFUSED.locked : QUOTE_REFUSED.failed;
}

export function useReceiver(
  draft: StartDraft,
  profile: ToolProfile | undefined,
  project: Project | undefined,
  way: ReturnType<typeof useStartMode>,
  update: (patch: Partial<StartDraft>) => void,
) {
  const client = useRpc();
  const { mode, settings, support } = way;
  const folder =
    draft.kind === "directory" ? draft.path : draft.kind === "managed" ? "독립 폴더" : (project?.path ?? "");
  const line = draft.handover && mode === "chat" ? settingsLine(settings ?? {}, support) : "";
  const key =
    draft.handover &&
    JSON.stringify([
      receiverKey(draft, { mode, ...settings }, folder),
      profile?.command,
      profile?.acp,
      profile?.promptArg,
      profile?.hooks,
      profile?.label,
      line,
    ]);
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
  const agreed = !!key && key === yes?.key;
  const matches = () => agreed && approved.current === yes && !composing();
  const [checking, setChecking] = useState(false);
  const [message, setMessage] = useState("");
  const [failed, setFailed] = useState(false);
  const masked = useRef(draft.prompt);
  // A handover enters the form already masked. An edit must pass the same check before it can be stored or sent.
  const check = async () => {
    if (!matches()) return false;
    if (masked.current === draft.prompt) return true;
    setChecking(true);
    setMessage("");
    setFailed(false);
    try {
      const answer = await client.call("secrets.mask", { text: draft.prompt });
      if (!matches()) return false;
      masked.current = visibleText(answer.text);
      if (masked.current === draft.prompt) return true;
      update({ prompt: masked.current });
      setMessage("비밀 " + answer.count + "곳을 가렸습니다. 글을 다시 확인하세요.");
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
          "받는 도구 " + shown(profile.label),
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
    matches,
    checking,
    check,
    message,
    failed,
    tooLong,
    summary,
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
  const blocked = disabled || !summary || tooLong;
  return (
    <div className={s.field}>
      <p className={s.said}>{summary}</p>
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
      {offline && <p role="status">연결된 뒤에 보낼 수 있습니다.</p>}
      {tooLong && <p role="alert">지시문은 64 KiB까지 보낼 수 있습니다.</p>}
      {checking && <p role="status">비밀이 있는지 확인하는 중…</p>}
      {message && <p role="alert">{message}</p>}
    </div>
  );
}

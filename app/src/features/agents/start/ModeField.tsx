import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useMemo, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { AgentMode, ChatSupport, ToolProfile } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import s from "../Agents.module.css";
import { AcpCommand } from "../chat/AcpCommand";
import { PI_UNASKED } from "../chat/toolText";
import { shown } from "../chat/unseen";
import { blocksStart, firstMode, limitsRights, type Ready, rightsText } from "./chatMode";
import {
  choiceOf,
  chosenMode,
  gone,
  lastChoice,
  parseSettings,
  placeOf,
  type StartChoice,
  settingsOf,
} from "./choices";
import type { StartDraft } from "./startDraft";
import { ToolFacts } from "./ToolFacts";

/** How the chosen tool is run: what it answered about conversations, and the way and values that follow from it. */
export function useStartMode(selected: ToolProfile | undefined, draft: StartDraft, terminalUnavailable = false) {
  const profile = selected?.id;
  // A request on its way to the daemon stays as it was, whatever the tool answers now.
  const sent = draft.profile === profile ? draft.sent : undefined;
  const client = useRpc();
  const qc = useQueryClient();
  const params = { profile: profile ?? "" };
  const query = useRpcQuery("agents.capabilities", params, { enabled: !!profile, staleTime: 0 });
  const failed = query.isError;
  const support = failed ? undefined : query.data;
  const tool = profile ?? "";
  const place = placeOf(draft);
  // Read once for a place and a tool: a start in another window changes nothing in an open form.
  const last = useMemo(
    () => (draft.past || draft.context ? {} : lastChoice(place, tool)),
    [place, tool, draft.past, draft.context],
  );
  const kept = sent ? { ...draft.sentSettings, mode: sent } : choiceOf(draft, tool, support, last);
  const wanted = (draft.handover || draft.context) && !sent ? chosenMode(draft, tool) : kept.mode;
  // Keep the terminal fallback visible while rechecking a failed lookup. A different answer needs a new press.
  const retrying = !support && query.isFetching && query.errorUpdatedAt > 0;
  const first =
    (draft.handover || draft.context) && support?.state === "ready" ? "chat" : firstMode(support, failed || retrying);
  const mode = draft.past ? "chat" : !sent && support?.state === "terminal" ? "cli" : (wanted ?? first);
  const choice: StartChoice = { ...kept, ...(mode && { mode }) };
  const settings = settingsOf(choice);
  // A terminal needs no answer of the tool's, and a conversation that was chosen here only for its values.
  const chosen = kept.mode === "cli" || (chosenMode(draft, tool) === "chat" && !settings);
  // A request that may have arrived is sent again as it was.
  const missing = !sent && mode === "chat" ? gone(choice, support) : undefined;
  // Pi cannot ask for approval. Give its warning and the fresh answer time on screen together,
  // including when the user picked Chat by hand while the connection was being checked.
  const pi = selected?.hooks === "pi" && !sent && mode === "chat";
  const answer = pi && !query.isFetching && support?.state === "ready" ? support : undefined;
  const [seen, setSeen] = useState<ChatSupport>();
  useEffect(() => {
    setSeen(undefined);
    if (!answer) return;
    let timer: number;
    const frame = requestAnimationFrame(() => {
      timer = window.setTimeout(() => setSeen(answer), 500);
    });
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  }, [answer]);
  return {
    support,
    error: query.error,
    mode,
    choice,
    settings,
    /** The chosen value the tool does not list any more. */
    missing,
    blocked: (mode === "cli" && terminalUnavailable) || !!missing || (!sent && !!mode && blocksStart(mode, support)),
    /** A start without a choice of the user's waits for the answer. */
    asking: !mode || (!sent && !chosen && query.isFetching) || (pi && (query.isFetching || seen !== answer)),
    checking: query.isFetching,
    failed,
    /** A new warning always requires a fresh press, whichever mode was chosen. */
    warns: !sent && support?.state === "ready" && limitsRights(support),
    /** Asks the tool again; the answer takes the place of the remembered one. */
    recheck: async () => {
      const queryKey = ["agents.capabilities", params];
      await qc.cancelQueries({ queryKey, exact: true });
      await qc
        .fetchQuery({
          queryKey,
          queryFn: ({ signal }) => client.call("agents.capabilities", { ...params, fresh: true }, { signal }),
          staleTime: 0,
          retry: false,
          networkMode: "always",
        })
        // The field says it from the query.
        .catch(() => {});
    },
  };
}

interface Held {
  draft: StartDraft;
  profile: string | undefined;
  /** The way and the values that were shown. */
  mode: AgentMode | undefined;
  values: string;
  /** Whether it was already said that a conversation leaves out rights. */
  warned: boolean;
}
const NO_VALUES = "{}";

/** Whether what the answer made of the way and the values is what was shown at the press. */
function asShown(held: Held, mode: AgentMode | undefined, values: string): boolean {
  // A terminal shows no values and takes none.
  if (held.mode === mode) return mode === "cli" || held.values === values;
  // The way was open: the answer decides it, but values that were shown go only with a conversation.
  return !held.mode && held.values === (mode === "cli" ? NO_VALUES : values);
}

/**
 * A [시작] pressed while the tool is still asked. It holds for what was on the screen: a change drops
 * it, and so does an answer that blocks, that brings another way or other values, that first says which
 * rights a last conversation leaves out, or a question that fails.
 */
export function useHeldStart(
  way: Pick<ReturnType<typeof useStartMode>, "asking" | "failed" | "mode" | "choice" | "warns">,
  draft: StartDraft,
  profile: string | undefined,
  ready: boolean,
  start: () => void,
) {
  const { asking, failed, mode, choice, warns } = way;
  const [held, setHeld] = useState<Held>();
  const delegation = mode === "chat" && draft.delegation?.tool === profile ? draft.delegation?.pairs : undefined;
  const values = JSON.stringify({ ...parseSettings(choice), delegation });
  useEffect(() => {
    if (!held) return;
    const same = held.draft === draft && held.profile === profile && asShown(held, mode, values);
    const unread = warns && !held.warned;
    if (same && ready && asking && !unread) return;
    setHeld(undefined);
    if (same && ready && !failed && !unread) start();
  });
  return { held: !!held, hold: () => setHeld({ draft, profile, mode, values, warned: warns }) };
}

/** The options of the profile's command that a conversation drops, above all those about rights. */
function Dropped({ support, profile }: { support: Ready; profile: ToolProfile }) {
  const { ignored } = support;
  const rights = rightsText(support, profile.hooks);
  return (
    <>
      {!ignored && <p>명령에서 쓰이지 않는 선택지를 알아내지 못했습니다.</p>}
      {!!ignored?.length && (
        <p>명령의 {ignored.map((option) => shown(option.name)).join(", ")}은 대화에서 쓰이지 않습니다.</p>
      )}
      {profile.hooks !== "pi" && rights && <p>{rights}</p>}
    </>
  );
}

export function Answer({
  support,
  error,
  mode,
  profile,
}: {
  support?: ChatSupport;
  error: RpcError | null;
  mode?: AgentMode;
  profile: ToolProfile;
}) {
  const tool = shown(profile.label);
  if (error) return <p>{shown(messageText(error.code, error.detail, error.diagnosticId))}</p>;
  if (!support) return <p>도구를 확인하는 중…</p>;
  if (support.state === "ready")
    return (
      <>
        <p>{mode === "chat" ? "Devbox에서 지시하고 답을 봅니다." : "도구의 터미널 화면에서 직접 씁니다."}</p>
        {mode === "cli" && limitsRights(support) && (
          <p>터미널은 명령에 적힌 권한을 씁니다. 실제 권한은 확인할 수 없습니다.</p>
        )}
        <Dropped support={support} profile={profile} />
      </>
    );
  return (
    <>
      <p>{supportText(support, tool, "[다시 확인]을 누르세요")}</p>
      {support.state === "failed" && <p className={s.said}>{shown(support.message)}</p>}
    </>
  );
}

/** Why a tool cannot hold a conversation now. `again` ends what a signed-out tool is told. */
export function supportText(support: Exclude<ChatSupport, Ready>, tool: string, again: string): string {
  switch (support.state) {
    case "terminal":
      return shown(support.message);
    case "unsupported":
      return `${tool}는 아직 터미널로만 시작할 수 있습니다.`;
    case "missing":
      return messageText("agents.tool_missing", { command: shown(support.command) });
    case "old":
      return `대화에는 ${tool} ${shown(support.needs)} 이상이 필요합니다.${support.version ? ` 지금은 ${shown(support.version)}입니다.` : ""}`;
    case "signIn":
      return `${tool}에 로그인하지 않았습니다. 터미널에서 로그인한 뒤 ${again}.`;
    case "failed":
      return `${tool}를 대화로 열지 못했습니다.`;
  }
}

/** [실행 방식]: a conversation in Devbox or the tool's own terminal. */
export function ModeField({
  state,
  profile,
  disabled,
  onPick,
  terminalUnavailable,
}: {
  terminalUnavailable?: boolean;
  state: Omit<ReturnType<typeof useStartMode>, "choice" | "settings" | "missing" | "warns">;
  profile: ToolProfile;
  disabled: boolean;
  onPick: (mode: AgentMode) => void;
}) {
  const uid = useId();
  const { support, error, mode } = state;
  const terminalOnly = support?.state === "unsupported" || support?.state === "terminal";
  const again = !!error || (!!support && support.state !== "ready" && !terminalOnly);
  return (
    <fieldset className={s.places} disabled={disabled}>
      <legend>실행 방식</legend>
      <div className={s.choices}>
        {(["chat", "cli"] as const).map((way) => (
          <label key={way} className={s.check}>
            <input
              type="radio"
              name={`${uid}-mode`}
              checked={mode === way}
              disabled={way === "chat" && terminalOnly}
              aria-disabled={(way === "cli" && terminalUnavailable) || undefined}
              onChange={() => {
                if (way !== "cli" || !terminalUnavailable) onPick(way);
              }}
            />
            {way === "chat" ? "대화" : "터미널"}
          </label>
        ))}
      </div>
      <div className={s.muted} role="status">
        {profile.hooks === "pi" && <p>{PI_UNASKED}</p>}
        {profile.acp && (
          <>
            <AcpCommand words={profile.acp} />
            <p>폴더에서 쓸지 묻기 전에 빈 폴더에서 이 명령으로 연결 시험을 합니다.</p>
          </>
        )}
        {profile.hooks === "omp" && mode === "cli" && profile.promptArg == null && (
          <p>지시문은 omp에 보내지 않습니다. 시작한 뒤 첫 지시를 터미널에 직접 입력하세요.</p>
        )}
        {terminalUnavailable && <p>이 도구는 터미널에서 첫 지시를 받지 않습니다</p>}
        {terminalUnavailable && support?.state === "unsupported" ? (
          <p>이 도구로 인계할 수 없습니다. 다른 도구를 고르세요.</p>
        ) : (
          <Answer support={support} error={error} mode={mode} profile={profile} />
        )}
      </div>
      {again && (
        <div>
          <Button size="sm" disabled={state.checking} onClick={() => void state.recheck()}>
            다시 확인
          </Button>
        </div>
      )}
      {mode === "chat" && support?.state === "ready" && (
        // A conversation with such a profile is one with the tool that its `acp` starts.
        <ToolFacts support={support} registered={profile.hooks === "none"} />
      )}
    </fieldset>
  );
}

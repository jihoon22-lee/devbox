import { useState } from "react";
import { RpcError } from "../../../rpc/client";
import type { ChatSupport, SignIn, ToolCheck, ToolPlace, ToolShell } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { shortFolder } from "../../../shell/homePath";
import { Button } from "../../../ui";
import { supportText } from "../../agents/start/ModeField";
import { useAgentsUi } from "../../agents/ui";
import { useCurrentProject } from "../../projects/store";
import { openSettings } from "../../settings/open";
import { chooseNewTerminalFolder, openNewTerminal } from "../../terminal/newTerminal";
import { runningPath } from "./toolChecks";

const SIGN_IN: Record<SignIn, string> = {
  file: "로그인 정보 파일 있음",
  noFile: "로그인 정보 파일 없음. 다른 방법으로 로그인했을 수 있습니다.",
  signedIn: "로그인됨",
  signedOut: "로그인되어 있지 않음",
  notChecked: "로그인 상태를 확인하지 못함",
};

function Place({ label, place, used }: { label: string; place: ToolPlace; used: boolean }) {
  return (
    <p>
      <span>{label}</span>{" "}
      {place.state === "found" ? (
        <code>{place.path}</code>
      ) : (
        { missing: "없음", noAnswer: "답 없음", notAsked: "확인하지 못함" }[place.state]
      )}
      {used && <strong> 사용 중</strong>}
    </p>
  );
}

/** The folder [터미널 열기] starts in: the project the lists show, otherwise home. */
function TerminalFolder({ disabled }: { disabled: boolean }) {
  const id = useCurrentProject((state) => state.id);
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const projects = useRpcQuery("projects.list", {}, { enabled: !!id });
  const path = projects.data?.items.find((project) => project.id === id)?.path;
  const shown = id ? path && shortFolder(path, home) : home ? shortFolder(home, home) : "홈";
  return (
    <div>
      <p>터미널을 열 폴더: {shown ?? "확인하지 못함"}</p>
      <Button
        size="sm"
        disabled={disabled || (!!id && !path)}
        onClick={() => void openNewTerminal({ at: path ? { folder: path } : "home" })}
      >
        터미널 열기
      </Button>{" "}
      <Button size="sm" disabled={disabled} onClick={() => chooseNewTerminalFolder()}>
        폴더 선택…
      </Button>
    </div>
  );
}

/**
 * What the tool said about conversations, asked only on the button. It holds for the executable and
 * version the card showed when it was asked: after a change it is neither drawn nor asked again.
 */
export function useChatCheck(profile: string | undefined, tool: ToolCheck) {
  const client = useRpc();
  const at = JSON.stringify([runningPath(tool), tool.version]);
  const [held, setHeld] = useState<{ at: string; support?: ChatSupport; error?: RpcError }>();
  const [asking, setAsking] = useState(false);
  if (held && held.at !== at) setHeld(undefined);
  return {
    answer: held?.at === at ? held : undefined,
    asking,
    async ask() {
      if (!profile) return;
      setAsking(true);
      setHeld(undefined);
      try {
        setHeld({ at, support: await client.call("agents.capabilities", { profile, fresh: true }) });
      } catch (error) {
        setHeld({ at, error: error instanceof RpcError ? error : new RpcError("internal") });
      } finally {
        setAsking(false);
      }
    },
  };
}

function ChatAnswer({ check, tool }: { check: ReturnType<typeof useChatCheck>; tool: string }) {
  if (check.asking) return <p>도구를 확인하는 중…</p>;
  const { support, error } = check.answer ?? {};
  if (error) return <p>{messageText(error.code, error.detail, error.diagnosticId)}</p>;
  if (!support) return null;
  if (support.state === "ready")
    return (
      <p>
        대화로 시작할 수 있습니다.{" "}
        {support.models ? `모델 ${support.models.length}개` : "모델 목록은 확인하지 못했습니다."}
      </p>
    );
  return (
    <>
      <p>{supportText(support, tool, "[대화 기능 확인]을 다시 누르세요")}</p>
      {support.state === "failed" && <p>{support.message}</p>}
    </>
  );
}

/** What a card shows when it is opened. */
export function ToolDetail({
  tool,
  name,
  agent,
  profile,
  chat,
  signInHint,
  disabled,
}: {
  tool: ToolCheck;
  name: string;
  agent: boolean;
  profile: string | undefined;
  chat: ReturnType<typeof useChatCheck>;
  signInHint: string | null | undefined;
  disabled: boolean;
}) {
  const { login, interactive, runs, signIn } = tool;
  const used = (shell: ToolShell) => runs === shell;
  return (
    <div>
      <Place label="로그인 셸" place={login} used={used("login")} />
      <Place label="대화형 셸" place={interactive} used={used("interactive")} />
      {login.state === "found" && interactive.state === "found" && login.path !== interactive.path && (
        <p>두 셸이 다른 실행 파일을 가리킵니다.</p>
      )}
      {signIn && <p>{SIGN_IN[signIn]}</p>}
      {signInHint && <p>{signInHint}</p>}
      <TerminalFolder disabled={disabled} />
      {agent && (
        <div>
          <Button size="sm" disabled={disabled} onClick={() => openSettings("agents")}>
            프로필 설정
          </Button>{" "}
          <Button
            size="sm"
            disabled={disabled || !profile}
            onClick={() => useAgentsUi.getState().setCreating(true, { prompt: "", profile: profile! })}
          >
            새 에이전트 작업
          </Button>{" "}
          <Button size="sm" disabled={disabled || !profile || chat.asking} onClick={() => void chat.ask()}>
            대화 기능 확인
          </Button>
          <p>도구를 잠깐 실행합니다. 모델은 부르지 않습니다.</p>
          <div role="status">
            <ChatAnswer check={chat} tool={name} />
          </div>
        </div>
      )}
    </div>
  );
}

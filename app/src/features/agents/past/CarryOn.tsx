import type { CarryOn as State } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { feedOf } from "../chat/feed";
import { numbered, shown } from "../chat/unseen";
import { useConversation, useFeedStatus } from "../chat/useFeed";
import { inOneLine } from "../history/historyText";
import type { AgentTask } from "../model";
import { Answer } from "../start/ModeField";
import { type StartDraft } from "../start/startDraft";
import type { useStart } from "../start/useStart";
import { useAgentsUi } from "../ui";
import { pastText, toolName } from "./carryText";

export function CarryOn({ task, carryOn }: { task: AgentTask; carryOn: State }) {
  const feed = feedOf(useRpc(), task.id);
  const chat = useConversation(feed);
  const status = useFeedStatus(feed);
  if (carryOn.state === "held") {
    const { id, title } = carryOn.task;
    return (
      <>
        <p>이미 이어서 하고 있습니다: {inOneLine(title)}</p>
        <Button
          onClick={() => {
            if (!composing()) mainWindow() ? void openTarget({ kind: "agent", id }) : openMain({ agent: id });
          }}
        >
          그 작업으로 가기
        </Button>
      </>
    );
  }
  if (carryOn.state === "no") return <p>{pastText(carryOn.reason, toolName(chat?.tool ?? task.profile))}</p>;
  const open = () => {
    if (!chat || composing()) return;
    const { reported, chosen } = chat;
    useAgentsUi.getState().setCreating(
      true,
      {
        past: { task: task.id, alone: carryOn.alone || !!task.imported },
        kind: "directory",
        path: "",
        profile: task.profile,
        mode: "chat",
        prompt: "",
        chosen: {
          [task.profile]: {
            model: reported.model ?? chosen.model ?? null,
            effort: reported.effort ?? chosen.effort ?? null,
            permission: null,
          },
        },
      },
      null,
    );
  };
  return (
    <>
      <Button variant="primary" aria-disabled={!chat || undefined} onClick={open}>
        이어서 하기
      </Button>
      {!chat &&
        (status.error ? (
          <p role="alert">
            대화 설정을 읽지 못했습니다. <Button onClick={feed.retry}>다시 시도</Button>
          </p>
        ) : (
          <p>대화 설정을 확인하는 중…</p>
        ))}
    </>
  );
}

/** A restored draft may no longer have the conversation in this window. */
export function useEarlier(draft: StartDraft) {
  const id = draft.past?.task ?? "";
  const client = useRpc();
  const held = id ? feedOf(client, id).conversation() : undefined;
  const read = useRpcQuery("agents.conversation", { id }, { enabled: !!id && !held });
  return { chat: id ? (held ?? read.data) : undefined, read };
}

export function FixedPlace({ draft, start }: { draft: StartDraft; start: ReturnType<typeof useStart> }) {
  const {
    profile,
    profiles,
    way,
    earlier: { chat, read },
  } = start;
  const { support, error, checking } = way;
  const source = start.source;
  return (
    <div>
      {source.error ? (
        <p role="alert">
          앞의 작업을 읽지 못했습니다.{" "}
          <Button
            aria-disabled={source.isFetching || undefined}
            onClick={() => !source.isFetching && void source.refetch()}
          >
            다시 시도
          </Button>
        </p>
      ) : source.data ? (
        <p>{inOneLine(source.data.title)}</p>
      ) : (
        <p>앞의 작업을 확인하는 중…</p>
      )}
      <p>
        도구 {shown(profile?.label ?? draft.profile ?? "")} · 위치{" "}
        {source.data && !source.error && numbered(source.data.workdir)}
      </p>
      <p>앞의 대화와 같은 도구와 폴더에서 이어집니다.</p>
      {chat?.reported.model && !way.choice.model && (
        <p>기본 모델을 확인할 수 없어 앞의 모델 {shown(chat.reported.model)}로 이어질 수 있습니다.</p>
      )}
      {chat?.reported.effort &&
        way.choice.effort === undefined &&
        (!way.choice.model || way.choice.model === chat.reported.model) && (
          <p>기본 추론 수준을 확인할 수 없어 앞의 추론 수준 {shown(chat.reported.effort)}로 이어질 수 있습니다.</p>
        )}
      {profiles.data && !profile && <p role="alert">도구를 찾을 수 없습니다.</p>}
      {start.changedTool && <p role="alert">앞의 대화와 도구가 달라 이어서 할 수 없습니다.</p>}
      {start.offline && <p role="status">연결된 뒤에 이어서 할 수 있습니다.</p>}
      {!chat &&
        (read.error ? (
          <p role="alert">
            대화 설정을 읽지 못했습니다.{" "}
            <Button
              aria-disabled={read.isFetching || undefined}
              onClick={() => !read.isFetching && void read.refetch()}
            >
              다시 시도
            </Button>
          </p>
        ) : (
          <p>대화 설정을 확인하는 중…</p>
        ))}
      {profile && <Answer profile={profile} mode="chat" support={support} error={error} />}
      {profile && (error || (support && support.state !== "ready")) && (
        <Button aria-disabled={checking || undefined} onClick={() => !checking && void way.recheck()}>
          다시 확인
        </Button>
      )}
    </div>
  );
}

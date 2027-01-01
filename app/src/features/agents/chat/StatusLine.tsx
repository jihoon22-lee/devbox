import { type ReactNode, useEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { ChatPending } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { openMain } from "../../../shell/openMain";
import { useVisibleClock } from "../../../shell/visibility";
import { useKept } from "../../../workbench/kept";
import { usePane } from "../../../workbench/pane";
import { activeChildren } from "../delegation/childText";
import { useChildren } from "../delegation/useChildren";
import { useAgentResult } from "../detail/data";
import { type AgentTask, elapsed, ownWorktree, toolLabel } from "../model";
import { repeatDraft, useAgentsUi } from "../ui";
import s from "./Chat.module.css";
import type { StatusAction } from "./chatStatus";
import { statusText } from "./chatText";
import type { Feed } from "./feed";
import { offerStop, stopHint } from "./stop";
import { asRpcError } from "./submission";
import { PassingButton } from "./toComposer";
import { useAskFirst } from "./useAskFirst";
import { useChatStatus } from "./useChatStatus";
import { useConfigure } from "./useConfigure";
import { useConversation, usePreparing } from "./useFeed";

/** Apart from what is announced: it changes every second. */
function Elapsed({ since }: { since: number }) {
  const clock = useVisibleClock(1000);
  return <span aria-hidden="true"> · {elapsed(Math.max(0, Math.floor((clock - since) / 1000)))}</span>;
}

/** The daemon's words for `turn_over` are written for steering. */
const refusalText = (error: RpcError) =>
  error.code === "agents.turn_over"
    ? "답변이 이미 끝났습니다"
    : messageText(error.code, error.detail, error.diagnosticId);

/** `about` names what was refused, so that nothing is said of what came after it. */
type Refusal = { about: string; error: RpcError };
/** The change that waits for the user, the one the line tells of. */
const waitingSetting = (pending: ChatPending[]) =>
  pending.find(({ state }) => state === "refused") ?? pending.find(({ state }) => state === "confirm");

/** The buttons of the line, and what became of the last press that was refused. */
function useActions(feed: Feed, task: AgentTask, popout: boolean | undefined, actions: StatusAction[]) {
  const { id } = task;
  const chat = useConversation(feed);
  const { state } = useRpcSession();
  const ask = useAskFirst();
  const apply = useAgentResult();
  const reopen = useRpcMutation("agents.reopen");
  const interrupt = useRpcMutation("agents.interrupt");
  const configure = useConfigure(feed, task);
  const [refusal, setRefusal] = useKept<Refusal | undefined>(`chat.status:${id}`, undefined);
  /** The turn whose stop is on its way, until the state tells of it. */
  const [stopping, setStopping] = useState<string>();
  const { active } = usePane();

  const generation = chat?.generation ?? 0;
  const turn = chat?.turn?.id;
  const setting = chat && waitingSetting(chat.pending);
  const attempt = async (about: string, run: () => Promise<unknown>) => {
    setRefusal(undefined);
    try {
      await run();
    } catch (failed) {
      setRefusal({ about, error: asRpcError(failed) });
    }
  };
  /** Opens the tool again and sends nothing. */
  const reconnect = () =>
    attempt(`reopen:${generation}`, async () => {
      const reopened = await ask.run(
        "재연결",
        async (answers) => {
          if (feed.conversation()?.needsNewTask) return;
          return reopen.mutateAsync({ id, generation, ...answers });
        },
        ownWorktree(task),
      );
      if (!reopened) return;
      apply(reopened);
      feed.retry();
    });
  const stop = () => {
    if (!turn || stopping === turn || state !== "ready") return;
    setStopping(turn);
    void attempt(`stop:${turn}`, async () => {
      await interrupt.mutateAsync({ id, generation, what: { type: "turn", turn } });
      // Until then the screen does not show that it stops, and a second press would ask for it again.
      await feed.restate();
    }).then(() => setStopping((now) => (now === turn ? undefined : now)));
  };
  const create = (draft: ReturnType<typeof repeatDraft>) => useAgentsUi.getState().setCreating(true, draft);
  // The new task form is the main window's.
  const toMain = { name: "주 창에서 열기", press: () => openMain({ agent: id }) };

  const offered = actions.includes("stop") && active;
  const latest = useRef(stop);
  latest.current = stop;
  useEffect(() => (offered ? offerStop(() => latest.current()) : undefined), [offered]);
  const later = !!turn && !!refusal?.about.startsWith("stop:") && refusal.about !== `stop:${turn}`;
  useEffect(() => {
    if (later) setRefusal(undefined);
  }, [later, setRefusal]);

  const changing = configure.doing?.key === setting?.key ? configure.doing?.type : undefined;
  const buttons: Record<StatusAction, { name: string; press(): unknown }> = {
    retry: { name: "다시 확인", press: feed.retry },
    newTask: popout ? toMain : { name: "같은 지시로 새 작업", press: () => create(repeatDraft(task)) },
    inTerminal: popout
      ? toMain
      : {
          name: "터미널에서 새로 시작",
          // The same folder: it may hold files this conversation made.
          press: () =>
            create({
              prompt: task.prompt,
              profile: task.profile,
              mode: "cli",
              ...(task.location === "project"
                ? { kind: "project", projectId: task.projectId }
                : { kind: "directory", path: task.workdir }),
            }),
        },
    reopen: { name: reopen.isPending ? "재연결하는 중…" : "재연결", press: reconnect },
    stop: { name: turn && stopping === turn ? "중단하는 중…" : "중단", press: stop },
    cancelSetting: {
      name: changing === "cancel" ? "취소하는 중…" : "변경 취소",
      press: () => configure.cancel(setting!.key),
    },
    confirmSetting: {
      name: changing === "set" ? "바꾸는 중…" : "확인하고 바꾸기",
      press: () => configure.confirm(setting!.key),
    },
  };
  const said =
    refusal &&
    ((actions.includes("reopen") && refusal.about === `reopen:${generation}`) ||
      (refusal.about.startsWith("stop:") && (!turn || refusal.about === `stop:${turn}`)))
      ? refusalText(refusal.error)
      : undefined;
  return {
    buttons,
    said,
    /** Whether its presses are ignored. [중단] waits for nothing else that is on its way. */
    off: (action: StatusAction) =>
      state !== "ready" ||
      (action === "stop" ? !!turn && stopping === turn : reopen.isPending || configure.busy || ask.asking),
    dialogs: (
      <>
        {ask.dialogs}
        {configure.dialogs}
      </>
    ),
  };
}

type Props = { task: AgentTask; feed: Feed; popout?: boolean };

/** Cancel open reconnect questions if the daemon requires a fresh approval. */
export function StatusLine(props: Props): ReactNode {
  const chat = useConversation(props.feed);
  return <Line key={chat?.needsNewTask ? "newTask" : "current"} {...props} chat={chat} />;
}

/** What the tool is doing or why it cannot go on, and what can be done about it. */
function Line({ task, feed, popout, chat }: Props & { chat: ReturnType<Feed["conversation"]> }): ReactNode {
  const status = useChatStatus(feed, task);
  const { row, actions, primary } = status;
  const preparing = usePreparing(feed);
  const children = useChildren(task.id, !!chat?.delegates && actions.includes("stop"));
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const { buttons, said, off, dialogs } = useActions(feed, task, popout, actions);
  const words = statusText(status, {
    chat,
    reason: task.reason,
    tool: toolLabel(profiles, task.profile),
    preparing,
    popout,
  });
  // A closed task cannot be opened again, whatever its tool was doing.
  if (row === 1) return dialogs;
  return (
    <>
      <div className={words || actions.length ? s.process : undefined}>
        {/* There before its words are: not every screen reader reads a box that comes with them. */}
        <div role="status">
          {words?.next ? <strong>{words.title}</strong> : words?.title}
          {words?.next && <div>{words.next}</div>}
          {words?.text && <div className={s.text}>{words.text}</div>}
        </div>
        {row === 12 && chat?.turn && <Elapsed since={chat.turn.startedMs} />}
        {actions.map((action, index) => (
          <PassingButton
            key={action}
            size="sm"
            variant={primary === "status" && index === 0 ? "primary" : undefined}
            title={action === "stop" ? stopHint(chat, activeChildren(children)) : undefined}
            off={off(action)}
            onClick={() => void buttons[action].press()}
          >
            {buttons[action].name}
          </PassingButton>
        ))}
        {actions.includes("inTerminal") && !popout && (
          <p className={s.note}>
            {actions.includes("reopen") && "[재연결]은 이 대화를 이어 엽니다. "}
            [터미널에서 새로 시작]은 같은 지시로 새 작업을 만들며 이 대화의 내용은 이어지지 않습니다.
          </p>
        )}
      </div>
      {said && (
        <p role="alert" className={s.process}>
          {said}
        </p>
      )}
      {dialogs}
    </>
  );
}

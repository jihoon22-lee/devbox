import { replaceEqualDeep } from "@tanstack/react-query";
import { type ReactNode, useRef } from "react";
import type { ChatConversation } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { shortFolder } from "../../../shell/homePath";
import { Button } from "../../../ui";
import { openNewTerminal } from "../../terminal/newTerminal";
import { useAgentResult } from "../detail/data";
import { type AgentTask, ownWorktree } from "../model";
import s from "./Chat.module.css";
import type { Feed } from "./feed";
import { AGAIN } from "./TrustDialog";
import { toolText } from "./toolText";
import { useAskFirst } from "./useAskFirst";
import { useConversation } from "./useFeed";
import { ignoreHeld, useHeadSaid } from "./useHeadSaid";

const SETTINGS = { use: "이 폴더의 도구 설정을 씁니다", without: "이 폴더의 도구 설정을 쓰지 않습니다" };
/** Of a tool nobody knows the settings of: the only answer it can have. */
const USED = "이 폴더에서 이 도구를 쓰기로 했습니다";

/** Why the folder's settings cannot be asked about now, as the daemon would refuse it. */
function changeBlocked(chat: ChatConversation): string | undefined {
  if (chat.compacting !== null) return "압축이 끝난 뒤에 바꿀 수 있습니다.";
  if (chat.turn || chat.sending !== null || chat.process === "starting") return "답변이 끝난 뒤에 바꿀 수 있습니다.";
  if (chat.requests.length) return "답을 기다리는 요청에 답한 뒤에 바꿀 수 있습니다.";
  if (chat.pending.some(({ state }) => state === "asked")) return "바꾼 설정을 확인한 뒤에 바꿀 수 있습니다.";
}

/** The same object while what is drawn is the same. */
function useFolderPart(feed: Feed) {
  const held = useRef<ReturnType<typeof part>>(undefined);
  const part = (chat: NonNullable<ReturnType<Feed["conversation"]>>) => ({
    settings: chat.folderSettings,
    needsNewTask: chat.needsNewTask,
    known: toolText(chat.tool).folder,
    canReopen: chat.process !== "unknown" && chat.generation > 0,
    blocked: changeBlocked(chat),
    generation: chat.generation,
    turn: chat.turn?.id,
  });
  return useConversation(feed, (chat) => {
    held.current = replaceEqualDeep(held.current, part(chat));
    return held.current;
  });
}

type Props = { feed: Feed; task: AgentTask; popout?: boolean };

/** Changing to a new task cancels any open question about reopening this folder. */
export function FolderLine(props: Props): ReactNode {
  const view = useFolderPart(props.feed);
  return <Folder key={view?.needsNewTask ? "newTask" : "current"} {...props} view={view} />;
}

/** The folder the tool really works in, and what it does with the folder's own settings. */
function Folder({ feed, task, popout, view }: Props & { view: ReturnType<typeof useFolderPart> }): ReactNode {
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const { state } = useRpcSession();
  const reopen = useRpcMutation("agents.reopen");
  const ask = useAskFirst();
  const apply = useAgentResult();
  const said = useHeadSaid(view?.blocked, view?.turn);
  if (!view) return null;

  const closed = task.state === "closed";
  const branch = task.branch ?? task.baseBranch;
  const { settings, known, generation, blocked } = view;
  const waiting = reopen.isPending || ask.asking;
  const off = !!blocked || waiting || state !== "ready";
  const canChange = !view.needsNewTask && (settings !== "notAsked" || waiting || (view.canReopen && !off));
  const [name, busyName] =
    settings === "notAsked" ? ["폴더 설정 다시 확인", "다시 확인하는 중…"] : ["바꾸기", "바꾸는 중…"];
  /** Ends the tool and opens the same conversation again; nothing is sent to it. */
  const change = () => {
    if (waiting || state !== "ready") return;
    if (blocked) return said.tell();
    void said.attempt(async () => {
      const reopened = await ask.run(
        AGAIN,
        async (answers) => {
          if (feed.conversation()?.needsNewTask) return;
          return reopen.mutateAsync({ id: task.id, generation, askAgain: true, ...answers });
        },
        ownWorktree(task),
      );
      if (!reopened) return;
      apply(reopened);
      feed.retry();
    });
  };
  return (
    <div className={s.headPart}>
      <div className={s.headLine}>
        <span className={s.folder}>
          <span title={task.workdir}>{shortFolder(task.workdir, home)}</span>
          {branch && ` · ${branch}`}
        </span>
        {settings && settings !== "notAsked" && <span>{known ? SETTINGS[settings] : USED}</span>}
        {settings && !closed && canChange && (
          <Button size="sm" variant="ghost" aria-disabled={off || undefined} onKeyDown={ignoreHeld} onClick={change}>
            {reopen.isPending ? busyName : name}
          </Button>
        )}
        {!popout && !closed && (
          <Button
            size="sm"
            variant="ghost"
            onKeyDown={ignoreHeld}
            onClick={() => void openNewTerminal({ at: { folder: task.workdir } })}
          >
            여기서 터미널 열기
          </Button>
        )}
      </div>
      <p role="status" className={s.said}>
        {said.text}
      </p>
      {ask.dialogs}
    </div>
  );
}

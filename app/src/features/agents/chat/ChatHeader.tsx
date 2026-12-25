import type { ReactNode } from "react";
import { HANDOVER } from "../limits";
import { type AgentTask, isChat } from "../model";
import { ToTerminal } from "../past/ToTerminal";
import s from "./Chat.module.css";
import { ContextMeter } from "./ContextMeter";
import { FolderLine } from "./FolderLine";
import type { Feed } from "./feed";
import { SettingPicker } from "./SettingPicker";
import { showFocused } from "./showFocused";
import { useConfigure } from "./useConfigure";
import { useConversation } from "./useFeed";

/** What the tool of a conversation works with. */
export function ChatHeader({
  feed,
  task,
  popout,
  onMoved,
  handover = HANDOVER,
}: {
  feed: Feed;
  task: AgentTask;
  popout?: boolean;
  handover?: boolean;
  onMoved?: () => void;
}): ReactNode {
  const known = useConversation(feed, () => true);
  const { refusal } = useConfigure(feed, task);
  if (!known) return null;
  return (
    <>
      <div className={s.top} onFocus={showFocused}>
        <div role="group" aria-label="대화 설정" className={s.settings}>
          <SettingPicker feed={feed} task={task} setting="model" />
          <SettingPicker feed={feed} task={task} setting="effort" />
          <SettingPicker feed={feed} task={task} setting="permission" />
        </div>
        {task.state !== "closed" && (
          <ToTerminal handover={handover && isChat(task)} feed={feed} task={task} onMoved={onMoved} />
        )}
        <ContextMeter feed={feed} task={task} />
        <FolderLine feed={feed} task={task} popout={popout} />
      </div>
      {refusal && task.state !== "closed" && (
        <p role="alert" className={s.process}>
          {refusal}
        </p>
      )}
    </>
  );
}

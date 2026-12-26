import { type ReactNode, useLayoutEffect, useRef } from "react";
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

function markEdges(line: HTMLElement) {
  line.toggleAttribute("data-more-left", line.scrollLeft > 1);
  line.toggleAttribute("data-more-right", line.scrollLeft + line.clientWidth < line.scrollWidth - 1);
}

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
  const line = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = line.current;
    if (!known || !box) return;
    const measure = () => markEdges(box);
    measure();
    const sizes = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(measure);
    sizes?.observe(box);
    // A model name or a button can change the scroll width without resizing the line.
    const contents = new MutationObserver(measure);
    contents.observe(box, { subtree: true, childList: true, characterData: true });
    return () => {
      sizes?.disconnect();
      contents.disconnect();
    };
  }, [known]);
  if (!known) return null;
  return (
    <>
      <div ref={line} className={s.top} onFocus={showFocused} onScroll={(event) => markEdges(event.currentTarget)}>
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

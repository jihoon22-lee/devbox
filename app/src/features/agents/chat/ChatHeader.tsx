import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { openConversation } from "../delegation/childActions";
import { DelegationDialog } from "../delegation/DelegationDialog";
import { delegationState } from "../delegation/delegationText";
import { supportsDelegation } from "../delegation/pairs";
import { HANDOVER } from "../limits";
import { type AgentTask, isChat } from "../model";
import { ToTerminal } from "../past/ToTerminal";
import { OutlineButton, PlanButton } from "../plans/WorkPlan";
import s from "./Chat.module.css";
import { ContextMeter } from "./ContextMeter";
import { FolderLine } from "./FolderLine";
import type { Feed } from "./feed";
import { SettingPicker } from "./SettingPicker";
import { showFocused } from "./showFocused";
import { shown } from "./unseen";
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
  const parent = useConversation(feed, (chat) => chat.delegatedBy);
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
        {parent && (
          <div className={s.settings}>
            <span>
              맡긴 대화: {shown(parent.title)}
              {parent.closed ? " (끝냄)" : ""}
            </span>
            <Button size="sm" onClick={() => openConversation(parent.id)}>
              열기
            </Button>
          </div>
        )}
        <div role="group" aria-label="대화 설정" className={s.settings}>
          <SettingPicker feed={feed} task={task} setting="model" />
          <SettingPicker feed={feed} task={task} setting="effort" />
          <SettingPicker feed={feed} task={task} setting="permission" />
        </div>
        {task.state !== "closed" && (
          <ToTerminal handover={handover && isChat(task)} feed={feed} task={task} onMoved={onMoved} />
        )}
        <OutlineButton key={`outline-${task.id}`} id={task.id} />
        <PlanButton key={`plan-${task.id}`} id={task.id} closed={task.state === "closed"} conversation />
        <ContextMeter feed={feed} task={task} />
        <FolderLine feed={feed} task={task} popout={popout} />
        {task.state !== "closed" && !task.delegatedBy && !task.imported && <DelegationButton feed={feed} task={task} />}
      </div>
      {refusal && task.state !== "closed" && (
        <p role="alert" className={s.process}>
          {refusal}
        </p>
      )}
    </>
  );
}

function DelegationButton({ feed, task }: { feed: Feed; task: AgentTask }) {
  const [open, setOpen] = useState(false);
  const child = useConversation(feed, (chat) => !!chat.delegatedBy);
  const known = useConversation(feed, (chat) => chat.delegates);
  const support = useRpcQuery("agents.capabilities", { profile: task.profile }, { enabled: !child });
  const available = !child && !support.isError && supportsDelegation(support.data);
  const state = useRpcQuery("agents.delegation", { id: task.id }, { enabled: !child && !!known, staleTime: 0 });
  const chat = useConversation(feed, (now) => (open ? now : undefined)) ?? feed.conversation();
  if (!chat || (!open && (child || (!available && !(known && state.data?.enabled)) || (known && !state.data))))
    return null;
  return (
    <>
      <Button size="sm" aria-live="polite" onClick={() => setOpen(true)}>
        {delegationState(!!state.data?.enabled)}
      </Button>
      {open && <DelegationDialog of={{ task, chat, revokeOnly: !available }} onClose={() => setOpen(false)} />}
    </>
  );
}

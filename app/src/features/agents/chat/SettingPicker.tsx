import { replaceEqualDeep } from "@tanstack/react-query";
import { ChevronDown, Lock } from "lucide-react";
import { type ReactNode, useRef } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, ChoiceMenu } from "../../../ui";
import type { ButtonProps } from "../../../ui/Button";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import { SETTING } from "./chatText";
import type { Feed } from "./feed";
import { type SettingKey, type SettingView, settingText, settingView } from "./settingView";
import { toolText } from "./toolText";
import { useConfigure } from "./useConfigure";
import { useConversation } from "./useFeed";

const OPENS = ["Enter", " ", "ArrowDown"];

/** The same object while the setting is the same: what else changes in a conversation draws nothing again. */
function useSettingView(feed: Feed, key: SettingKey): SettingView | undefined {
  const held = useRef<SettingView>(undefined);
  return useConversation(feed, (chat) => {
    held.current = replaceEqualDeep(held.current, settingView(chat, key, toolText(chat.tool)));
    return held.current;
  });
}

/** The button that opens the list of a setting. Without choices the list says why. `off`: it waits. */
export function SettingMenu({
  name,
  view: { choices, chosen, message },
  told,
  off,
  onChoose,
  children,
  ...button
}: {
  name: string;
  view: Pick<SettingView, "choices" | "chosen" | "message">;
  /** Above the message. */
  told?: string;
  off: boolean;
  onChoose(value: string | null): void;
} & Omit<ButtonProps, "onPointerDown" | "onKeyDown" | "name">) {
  const locked = !choices.length;
  return (
    <ChoiceMenu
      label={name}
      choices={choices}
      value={chosen}
      onChoose={onChoose}
      message={[told, message].filter(Boolean).join("\n") || undefined}
      trigger={
        <Button
          aria-description={locked ? message : undefined}
          {...button}
          // Not `disabled`, which takes the focus away.
          aria-disabled={off || undefined}
          onPointerDown={(event) => off && event.preventDefault()}
          // Only what opens the list: the shortcuts of the app still work.
          onKeyDown={(event) => off && OPENS.includes(event.key) && event.preventDefault()}
        >
          <span>{children}</span>
          {locked ? <Lock size={12} aria-hidden="true" /> : <ChevronDown size={12} aria-hidden="true" />}
        </Button>
      }
    />
  );
}

/** The button of a setting, and its list. */
function Choices({
  feed,
  task,
  setting,
  view,
}: {
  feed: Feed;
  task: AgentTask;
  setting: SettingKey;
  view: SettingView;
}) {
  const detail = useConversation(feed, (now) => now.reported.permission?.detail);
  const { state } = useRpcSession();
  const { choose, busy, dialogs } = useConfigure(feed, task);
  const name = SETTING[setting];
  const text = `${name}: ${settingText(view)}`;
  return (
    <>
      <SettingMenu
        name={name}
        view={view}
        told={setting === "permission" && detail ? `도구가 말한 권한: ${detail}` : undefined}
        off={busy || state !== "ready"}
        onChoose={(value) => choose(setting, value)}
        size="sm"
        variant="ghost"
        className={s.setting}
        title={text}
      >
        {text}
      </SettingMenu>
      {dialogs}
    </>
  );
}

/** One setting of a conversation: what the tool uses, what was chosen, and the way to choose. */
export function SettingPicker({
  feed,
  task,
  setting,
}: {
  feed: Feed;
  task: AgentTask;
  setting: SettingKey;
}): ReactNode {
  const view = useSettingView(feed, setting);
  const process = useConversation(feed, (now) => (now.needsNewTask ? "readOnly" : now.process));
  if (!view) return null;
  // Unmount Choices, including an open menu or permission question.
  if (task.state === "closed" || process === "readOnly") return <span>{`${SETTING[setting]}: ${view.now}`}</span>;
  return (
    <>
      {process === "unknown" ? (
        <span>{`${SETTING[setting]}: ${settingText(view)}`}</span>
      ) : (
        <Choices feed={feed} task={task} setting={setting} view={view} />
      )}
      {view.below && <p className={s.note}>{view.below}</p>}
    </>
  );
}

import type { ReactNode } from "react";
import { create } from "zustand";
import type { ChatConversation, SettingChange, SettingKey } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { type AgentTask, ownWorktree } from "../model";
import type { Feed } from "./feed";
import { dropsEffort, widening } from "./settingView";
import { asRpcError } from "./submission";
import { toolText } from "./toolText";
import { useAskFirst, type Widening } from "./useAskFirst";
import { useConversation } from "./useFeed";

/** One kind of change of one setting. */
interface Doing {
  type: SettingChange["type"];
  key: SettingKey;
}
interface Change {
  /** What is on its way. */
  doing?: Doing;
  /** Why the last one was not taken. */
  refusal?: string;
}
const NONE: Change = {};
/** One for each task: its buttons lock together, wherever they stand. */
const useChanges = create<{ byTask: Record<string, Change> }>(() => ({ byTask: {} }));
const put = (task: string, change: Change) =>
  useChanges.setState(({ byTask }) => ({ byTask: { ...byTask, [task]: change } }));
/** For tests. */
export const forgetChanges = () => useChanges.setState({ byTask: {} });

/** The one way in which a setting of a conversation is changed. */
export function useConfigure(
  feed: Feed,
  task: AgentTask,
): {
  choose(key: SettingKey, value: string | null): void;
  /** Takes back a change that is not in use. */
  cancel(key: SettingKey): void;
  /** Sends a change that waits for the user again, and lets them answer what it asks. */
  confirm(key: SettingKey): void;
  busy: boolean;
  /** Which change it is that is on its way: its button says so, and no other. */
  doing?: Doing;
  refusal?: string;
  dialogs: ReactNode;
} {
  const { id } = task;
  const { doing, refusal } = useChanges(({ byTask }) => byTask[id] ?? NONE);
  const { state } = useRpcSession();
  const { mutateAsync } = useRpcMutation("agents.configure");
  const ask = useAskFirst();
  const needsNewTask = useConversation(feed, (chat) => chat.needsNewTask);

  /** `from`: what the user saw. An answer to a question goes with the same numbers, so it is about that. */
  const send = async (from: ChatConversation, change: SettingChange, widen?: Widening) => {
    const { generation, settingsVersion: version } = from;
    const changed = await ask.run(
      "적용",
      async (answers) => {
        // A confirmation or the second half of a model change can outlive the first opening.
        if (from.needsNewTask || feed.conversation()?.needsNewTask) return;
        return mutateAsync({ id, generation, version, change, ...answers });
      },
      ownWorktree(task),
      widen,
    );
    // An older reply may have the same timeline head as the rejection.
    if (!changed || feed.conversation()?.needsNewTask) return;
    feed.accept(changed);
    return changed;
  };
  const attempt = async (doing: Doing, run: (from: ChatConversation, reset: () => void) => Promise<unknown>) => {
    const from = feed.conversation();
    // Two with one number: the second would be refused.
    if (!from || from.needsNewTask || task.state === "closed") return;
    if (state !== "ready" || useChanges.getState().byTask[id]?.doing) return;
    put(id, { doing });
    let refused: string | undefined;
    try {
      const result = await run(from, () => {
        refused = "추론은 도구 설정대로 바뀌었습니다.";
      });
      if (result) refused = undefined;
    } catch (failed) {
      const { code, detail, diagnosticId } = asRpcError(failed);
      refused = [refused, messageText(code, detail, diagnosticId)].filter(Boolean).join(" ");
    } finally {
      put(id, { refusal: feed.conversation()?.needsNewTask ? undefined : refused });
    }
  };
  const set = (from: ChatConversation, key: SettingKey, value: string | null) =>
    send(
      from,
      { type: "set", key, value },
      key === "permission" ? widening(from, value, toolText(from.tool)) : undefined,
    );

  return {
    choose: (key, value) =>
      void attempt({ type: "set", key }, async (from, reset) => {
        const model = key === "model" ? from.models?.find((each) => each.value === value) : undefined;
        // First the effort: with it the new model would be refused.
        if (!dropsEffort(from, model)) return set(from, key, value);
        const at = await set(from, "effort", null);
        if (!at) return;
        reset();
        return set(at, key, value);
      }),
    cancel: (key) =>
      void attempt({ type: "cancel", key }, (from) =>
        send(
          from,
          { type: "cancel", key },
          // Asked about only where the tool may allow less by now. What it goes back to is not told.
          key === "permission"
            ? {
                ...widening(from, null, toolText(from.tool)),
                next: "바꾸기 전의 권한",
                note: "지금보다 넓을 수 있습니다.",
              }
            : undefined,
        ),
      ),
    confirm: (key) =>
      void attempt({ type: "set", key }, async (from) => {
        const row = from.pending.find((pending) => pending.key === key && pending.state === "confirm");
        if (row) await set(from, key, row.value);
      }),
    busy: !needsNewTask && !!doing,
    doing: needsNewTask ? undefined : doing,
    refusal: needsNewTask ? undefined : refusal,
    dialogs: ask.dialogs,
  };
}

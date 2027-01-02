import type { ChatConversation, ChatQueue, PendingState, QueuedInstruction } from "../../../rpc/gen/rpc";
import { QUOTE_REFUSED } from "../quotes/addQuote";
import { startAgain } from "./chatText";
import { toolText } from "./toolText";

/** How long a tool may give no sign before the screen says so, and how long it may take to stop. */
const QUIET_MS = 30_000;
const STOP_MS = 10_000;

export interface StatusInput {
  closed: boolean;
  /** The task failed, or the conversation tells of a failure. */
  failed: boolean;
  /** `error`: only while there is nothing at all to show. */
  read: "loading" | "error" | "ready";
  chat?: ChatConversation;
  /** How many ms the screen has known a state by now that began at `sinceMs`, a time of the daemon. */
  waited(sinceMs: number): number;
  /** Something is written, and it is marked as a command. */
  text: boolean;
  command: boolean;
  parts?: "none" | "ready" | "loading" | "failed" | "masking" | "checking" | "tooLong" | "conflict";
  images?: boolean;
}
export type StatusAction = "retry" | "newTask" | "inTerminal" | "reopen" | "stop" | "cancelSetting" | "confirmSetting";
export interface ChatStatus {
  /** Which state it is: the first of `chatStatus`, from the top, that fits. `statusText` has its words. */
  row: number;
  /** The buttons of the status line. The first is the primary one if `primary` is `status`. */
  actions: StatusAction[];
  compose: {
    /** `locked`: a text can be written and not sent. */
    state: "none" | "locked" | "open";
    how: "send" | "queue";
    /** The turn an instruction can be added to, and the one that can be stopped to send it instead, once one is written. */
    steer?: string;
    instead?: string;
    reason?: string;
  };
  /** `queue`: going on with it. `check`: looking for an instruction whose delivery is not confirmed. */
  primary: "status" | "request" | "queue" | "check" | "compose" | null;
}

/** Those that wait for their turn: not the one that goes out first by itself. */
export const reservedOf = ({ items, direct }: ChatQueue): QueuedInstruction[] =>
  items.filter((item) => item.state === "queued" && item.id !== direct);

/** A setting can wait for consent or room even when there are no reservations. */
export const holdsBack = (queue: ChatQueue): boolean =>
  queue.paused === "trust" || (queue.paused !== null && (queue.reopening === true || reservedOf(queue).length > 0));

/** Whether the queue has [계속]: nothing else has to be settled first. */
export function resumable({ queue, needsNewTask }: ChatConversation, failed: boolean): boolean {
  return !needsNewTask && !failed && holdsBack(queue) && queue.paused !== "unknown" && queue.paused !== "setting";
}

/**
 * What an open conversation is doing and what can be done with it now. The status line, the queue, the
 * requests and the composer all draw this answer: none of them decides for itself.
 */
export function chatStatus({
  closed,
  failed,
  read,
  chat,
  waited,
  text,
  command,
  parts = "none",
  images = parts !== "none",
}: StatusInput): ChatStatus {
  if (closed) return { row: 1, actions: [], compose: { state: "none", how: "send" }, primary: null };
  const locked = (row: number, ...actions: StatusAction[]): ChatStatus => ({
    row,
    actions,
    compose: { state: "locked", how: "send" },
    primary: actions.length ? "status" : "compose",
  });
  if (!chat) return read === "error" ? locked(3, "retry") : locked(2);
  if (chat.needsNewTask || (failed && chat.generation === 0)) return locked(4, "newTask");
  const { process, turn, sending, compacting, requests, queue } = chat;
  if (failed) {
    if (!chat.failure || !startAgain(chat.failure)) return locked(5, "reopen");
    const why = chat.failure.type === "open" ? chat.failure.why.type : undefined;
    // The tool would say the same again.
    if (why === "notReopened") return locked(5, "inTerminal");
    // Without a record there is nothing to open again.
    return why === "gone" ? locked(5, "inTerminal", "reopen") : locked(5, "reopen", "inTerminal");
  }
  if (process === "unknown") return locked(6, "reopen");

  /** With nothing written, going on with a queue that was stopped comes before writing. */
  const next = resumable(chat, failed) && !text ? "queue" : "compose";
  const reason =
    parts === "conflict"
      ? "보내기 전에 어느 창의 변경을 쓸지 선택하세요."
      : command && parts !== "none"
        ? "명령에는 그림과 인용을 함께 보낼 수 없습니다. 빼거나 명령 표시를 떼세요."
        : parts === "tooLong"
          ? QUOTE_REFUSED.tooLong
          : parts === "checking"
            ? "앞의 지시를 보냈는지 확인하는 중입니다. 확인이 끝난 뒤 다시 보내세요."
            : parts === "masking"
              ? "비밀을 확인하는 중입니다"
              : parts === "loading"
                ? "그림을 올리는 중입니다"
                : parts === "failed"
                  ? "올리지 못한 그림을 빼거나 다시 넣으세요"
                  : images && !text
                    ? "그림과 함께 보낼 글을 쓰세요"
                    : undefined;
  const open = (
    row: number,
    actions: StatusAction[] = [],
    primary: ChatStatus["primary"] = next,
    compose: Partial<ChatStatus["compose"]> = {},
  ): ChatStatus => ({
    row,
    actions,
    compose: { state: reason ? "locked" : "open", how: "queue", ...compose, ...(reason && { reason }) },
    primary,
  });
  /** The tool gives no sign: opening it again is what helps. */
  const quiet = (since: number) => waited(since) > QUIET_MS;
  const waits = (row: number, since: number) => (quiet(since) ? open(row, ["reopen"], "status") : open(row));

  if (process === "starting") return open(7);
  if (turn) {
    if (chat.stopping !== null) {
      // Only an answer asked for the stop: the tool may go on, so the turn can still be interrupted.
      const stop: StatusAction[] = chat.interrupting ? [] : ["stop"];
      return waited(chat.stopping) > STOP_MS ? open(8, ["reopen", ...stop], "status") : open(9, stop);
    }
    if (compacting !== null) return open(10, ["stop"]);
    const joins = images
      ? {}
      : {
          steer: !command && chat.features.steer ? turn.id : undefined,
          instead: turn.id,
        };
    return requests.length ? open(11, ["stop"], "request", joins) : open(12, ["stop"], next, joins);
  }
  if (compacting !== null) return waits(13, compacting);
  if (sending !== null) return waits(14, sending);
  if (requests.length) return open(15, [], "request");

  const setting = (state: PendingState) => chat.pending.filter((pending) => pending.state === state);
  if (setting("refused").length) return open(16, ["cancelSetting"], "status");
  if (setting("confirm").length) return open(17, ["confirmSetting", "cancelSetting"], "status");
  if (setting("waiting").length && queue.paused === "trust") return open(18, [], "queue");
  if (setting("asked").some((pending) => quiet(pending.atMs))) return open(19, ["reopen"], "status");
  // The daemon takes no second one while an instruction waits to go first.
  const how = queue.direct === null ? "send" : "queue";
  if (chat.pending.length) return open(20, [], next, { how });
  // Only a tool that rests can be opened again to look into its record.
  const unsure = queue.items.some((item) => item.state === "unknown") && toolText(chat.tool).history;
  return open(process === "off" ? 21 : 22, [], unsure ? "check" : next, { how });
}

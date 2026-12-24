import { create } from "zustand";
import type { Feed } from "./feed";

/** How long after the tool is open its record may take to be read. */
const WAIT_MS = 5000;

/** Looking for an instruction in the record of the tool, and what came of it. */
export type RecordCheck = { instruction: string } & (
  | { state: "reading" }
  /** The user has to settle it. That it was not found does not mean that it did not arrive. */
  | { state: "notFound" }
  /** The tool went off again before its record could be read. */
  | { state: "unread" }
  /** It left the queue. */
  | { state: "left"; fate: "sent" | "notSent" | "unsure" }
);

/** One for each task, outside of any screen: a tab that is hidden stops nothing. */
const useChecks = create<{ byTask: Record<string, RecordCheck | undefined> }>(() => ({ byTask: {} }));
const put = (task: string, check?: RecordCheck) =>
  useChecks.setState(({ byTask }) => ({ byTask: { ...byTask, [task]: check } }));

export const useRecordCheck = (task: string) => useChecks(({ byTask }) => byTask[task]);
export const forgetCheck = (task: string) => put(task);

/** `undefined`: nothing is to be told, because the instruction was settled another way. */
function outcome(feed: Feed, instruction: string, generation: number): Promise<RecordCheck | undefined> {
  return new Promise((resolve) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = () => {
      const now = feed.conversation();
      if (!now) return;
      const row = now.queue.items.find(({ id }) => id === instruction);
      if (!row) {
        const fate = feed.gone(instruction);
        if (fate !== "reading") end({ instruction, state: "left", fate });
        return;
      }
      if (row.state !== "unknown") return end();
      if (now.failure) return end({ instruction, state: "unread" });
      if (now.generation <= generation || now.process === "starting") return;
      if (now.process !== "on") return end({ instruction, state: "unread" });
      timer ??= setTimeout(() => end({ instruction, state: "notFound" }), WAIT_MS);
    };
    const leaves = [feed.subscribe("conversation", look), feed.subscribe("delivered", look)];
    const end = (check?: RecordCheck) => {
      for (const leave of leaves) leave();
      clearTimeout(timer);
      resolve(check);
    };
    look();
  });
}

/**
 * Opens the tool again, whose record tells whether `instruction` arrived. Sends nothing. `reopen`: false if the
 * user cancelled. Its errors are thrown on. Settles once the tool is being opened; what comes of it is in the store.
 */
export async function checkRecord(
  feed: Feed,
  instruction: string,
  reopen: (generation: number) => Promise<boolean>,
): Promise<void> {
  const task = feed.id;
  if (useChecks.getState().byTask[task]?.state === "reading") return;
  const generation = feed.conversation()?.generation ?? 0;
  put(task, { instruction, state: "reading" });
  const release = feed.retain();
  const end = (check?: RecordCheck) => {
    release();
    put(task, check);
  };
  try {
    if (await reopen(generation)) void outcome(feed, instruction, generation).then(end);
    else end();
  } catch (failed) {
    end();
    throw failed;
  }
}

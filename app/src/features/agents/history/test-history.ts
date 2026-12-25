import { act, waitFor } from "@testing-library/react";
import type { AgentHistoryEntry, AgentHistoryPage } from "../../../rpc/gen/rpc";
import type { ProjectWire } from "../../projects/test-wire";

export const entry = (id: string, over: Partial<AgentHistoryEntry> = {}): AgentHistoryEntry => ({
  id,
  title: `지난 작업 ${id}`,
  profile: "claude",
  mode: "chat",
  location: "project",
  projectId: "a",
  workdir: "/fixture/devbox",
  closedMs: 1,
  closedHow: "ended",
  found: null,
  ...over,
});

export const page = (items: AgentHistoryEntry[], over: Partial<AgentHistoryPage> = {}): AgentHistoryPage => ({
  items,
  next: null,
  filling: false,
  ...over,
});

/** React Query tells its observers in a timer of its own, which is set after the one here. */
const settled = (step: () => void) =>
  act(async () => {
    step();
    for (let i = 0; i < 2; i++) await new Promise((done) => setTimeout(done, 0));
  });

/** The questions of a history that is held, and the answers it gets. */
export function historyOf(wire: ProjectWire) {
  const reads = () => wire.requests("agents.history");
  return {
    reads,
    params: () => reads().map((request) => request.params),
    asked: (count: number) => waitFor(() => expect(reads()).toHaveLength(count)),
    reply: (result: AgentHistoryPage) => settled(() => wire.reply("agents.history", result)),
    fail: () => settled(() => wire.fail("agents.history")),
    /** `agents.changed`, or a deletion, as this and other windows get it. */
    say: (topic: "agents.changed" | "agents.history_deleted", rev = "2") =>
      settled(() => {
        for (const sub of wire.sent.filter((message) => message.type === "subscribe" && message.topic === topic))
          wire.deliver({
            type: "event",
            subId: sub.id,
            rev,
            payload: topic === "agents.changed" ? {} : { ids: ["x"] },
          });
      }),
  };
}

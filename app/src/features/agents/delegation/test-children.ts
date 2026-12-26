import type { AgentChild, AgentChildren, ChildState, TimelineItem } from "../../../rpc/gen/rpc";

export function child(state: ChildState = "running", number = 1, over: Partial<AgentChild> = {}): AgentChild {
  return {
    number,
    name: ["검토", "시험", "문서", "정리"][number - 1]!,
    profile: "codex",
    task: "t" + number,
    generation: number,
    title: null,
    state,
    request: null,
    sinceMs: Date.now() - 180000,
    answer: null,
    location: "directory",
    folder: "/work",
    branch: null,
    ...over,
  };
}
export function group(...children: AgentChild[]): AgentChildren {
  return {
    enabled: true,
    link: "on",
    used: children.length,
    limit: 3,
    running: children.filter((c) => c.state === "running" || c.state === "waiting").length,
    runningLimit: 2,
    children,
    news: [],
    refused: null,
  };
}
export function call(name: string, input = { child: "child-1" } as Record<string, string>): TimelineItem {
  return {
    position: 1,
    atMs: 1,
    turn: null,
    open: false,
    part: 0,
    shown: null,
    own: true,
    body: {
      kind: "tool",
      server: "devbox",
      name,
      input: JSON.stringify(input),
      output: { text: "", leftOut: 0 },
      status: "done",
    },
  };
}

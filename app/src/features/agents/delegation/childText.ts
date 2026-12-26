import type { AgentChild, AgentChildren, RefusedStart, SeenPair, TimelineItem } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";
import { elapsed } from "../model";
import { recheckText } from "./delegationText";

export { recheckText };

export function childState(child: AgentChild, nowMs: number): string {
  const ms = Math.max(0, nowMs - child.sinceMs);
  switch (child.state) {
    case "preparing":
      return "준비하는 중";
    case "running":
      return "실행 중 · " + elapsed(Math.floor(ms / 1000));
    case "waiting":
      return "답을 기다립니다";
    case "paused":
      return "지시가 멈춰 있습니다. 작업을 열어 예약 목록을 확인하세요.";
    case "stopping":
      return ms > 10000 ? "도구가 중단에 답하지 않습니다. 작업을 열어 [재연결]을 누르세요." : "중단 확인 중";
    case "unsure":
      return "시작 확인 필요";
    case "finished":
      return "끝났습니다";
    case "failed":
      return "실패했습니다";
    case "stopped":
      return "중단했습니다";
    case "inTerminal":
      return "터미널에서 이어 가는 중";
    case "closed":
      return "세션을 끝냈습니다";
    case "deleted":
      return "기록을 지웠습니다";
  }
}

export function childTitle(child: AgentChild, children: AgentChild[]) {
  const title = child.title || child.name;
  const collision = children.some((other) => other.number !== child.number && (other.title || other.name) === title);
  return collision ? title + " · " + child.number + "번" : title;
}

export function refusedText({ name, why, child }: RefusedStart, children: AgentChild[]) {
  const reason =
    why.kind === "confirm"
      ? recheckText(why.recheck)
      : why.kind === "permission"
        ? "이 대화의 권한보다 넓습니다"
        : shown(why.task.title) + " 작업이 같은 폴더에서 실행 중입니다";
  if (child !== undefined) {
    const task = children.find((c) => c.number === child);
    const title = task ? childTitle(task, children) : name + " · " + child + "번";
    return "‘" + shown(title) + "’에 지시를 보내지 않았습니다: " + reason;
  }
  return "‘" + shown(name) + "’를 시작하지 않았습니다: " + reason;
}
export const canStopChild = (child: AgentChild) =>
  child.task !== null && (child.state === "running" || child.state === "waiting" || child.state === "preparing");
export const activeChildren = (data?: AgentChildren) => data?.children.filter(canStopChild) ?? [];

const titles = new Map([
  ["list_targets", "맡길 대상 확인"],
  ["start_child", "작업 맡기기"],
  ["child_status", "맡긴 작업 확인"],
  ["send_child", "맡긴 작업에 지시"],
  ["stop_child", "맡긴 작업 중단"],
]);
/** Tool arguments are untrusted and may still be arriving in pieces. */
export function ownCall(item: TimelineItem, children?: AgentChildren, pairs?: SeenPair[]): string | undefined {
  return titleFor(item)(children, pairs);
}
export function titleFor(item: TimelineItem): (children?: AgentChildren, pairs?: SeenPair[]) => string | undefined {
  if (!item.own || item.body.kind !== "tool") return () => undefined;
  const { name, input } = item.body;
  const title = titles.get(name);
  if (!title || name === "list_targets") return () => title;
  try {
    const args = JSON.parse(input);
    const number = typeof args?.child === "string" ? /^child-([1-9]\d*)$/.exec(args.child)?.[1] : undefined;
    const started = /^Started child-(\d+)\b/.exec(item.body.output.text)?.[1];
    return (children, pairs) => {
      const child = children?.children.find((c) => c.number === Number(name === "start_child" ? started : number));
      const label =
        child?.name ??
        (name === "start_child"
          ? (pairs?.find((p) => p.id === args?.target)?.name ??
            children?.children.find((c) => c.name === args?.target)?.name)
          : undefined);
      return typeof label === "string" && label ? title + " · " + shown(label) : title;
    };
  } catch {
    return () => title;
  }
}

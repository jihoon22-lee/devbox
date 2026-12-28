import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import type { AgentChild, AgentChildren } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { useVisibleClock } from "../../../shell/visibility";
import { feedOf } from "../chat/feed";
import { shown } from "../chat/unseen";
import { useAskFirst } from "../chat/useAskFirst";
import { useConversation } from "../chat/useFeed";
import { useAgentResult } from "../detail/data";
import { type AgentTask, ownWorktree, toolLabel } from "../model";
import { ChildButton as Button } from "./ChildButton";
import s from "./Children.module.css";
import { addResult, failure, interruptChild, openConversation } from "./childActions";
import { activeChildren, canStopChild, childState, childTitle, refusedText } from "./childText";
import { budgetWarning } from "./delegationText";

function Missing({ task }: { task: AgentTask }) {
  const feed = feedOf(useRpc(), task.id);
  const generation = useConversation(feed, (chat) => (chat.turn ? undefined : chat.generation));
  const ask = useAskFirst();
  const apply = useAgentResult();
  const reopen = useRpcMutation("agents.reopen");
  const [error, setError] = useState("");
  const connect = async () => {
    if (generation === undefined || feed.conversation()?.turn) return;
    setError("");
    try {
      const result = await ask.run(
        "다시 열기",
        (answers) => reopen.mutateAsync({ id: task.id, generation, ...answers }),
        ownWorktree(task),
      );
      if (result) {
        apply(result);
        feed.retry();
      }
    } catch (e) {
      setError(failure(e));
    }
  };
  return (
    <>
      <div className={s.line}>
        <span role="status">위임 도구가 연결되지 않았습니다. 이 대화의 도구가 작업을 맡기지 못합니다.</span>
        {generation !== undefined && (
          <Button size="sm" off={reopen.isPending || ask.asking} onClick={connect}>
            다시 열기
          </Button>
        )}
      </div>
      {error && <p role="alert">{error}</p>}
      {ask.dialogs}
    </>
  );
}

function ChildLine({
  child,
  label,
  task,
  stopping,
  stop,
}: {
  child: AgentChild;
  label: string;
  task: AgentTask;
  stopping: boolean;
  stop(): void;
}) {
  const client = useRpc();
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const { state, task: id, answer, location, branch, folder } = child;
  const now = useVisibleClock(state === "running" || state === "stopping" ? 1000 : false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const add = async () => {
    setBusy(true);
    setError((await addResult(client, task, child)) ?? "");
    setBusy(false);
  };
  const place = location === "worktree" ? "새 작업 폴더 · " + (branch ?? "") : folder;
  const result = answer && ["finished", "failed", "stopped"].includes(state);
  return (
    <div className={s.child} role="group" aria-label={label}>
      <div className={s.line}>
        <strong>{label}</strong>
        {child.title && child.title !== child.name && " · " + shown(child.name)} ·{" "}
        {shown(toolLabel(profiles, child.profile))} ·{" "}
        <span aria-live={state === "running" ? "off" : "polite"}>{childState(child, now)}</span>
        {id && state !== "deleted" && (
          <>
            {state === "waiting" && child.request !== null && (
              <Button size="sm" onClick={() => openConversation(id, child.request)}>
                요청 보기
              </Button>
            )}
            {result && (
              <Button size="sm" off={busy} onClick={add}>
                결과를 지시에 넣기
              </Button>
            )}
            <Button size="sm" onClick={() => openConversation(id)}>
              열기
            </Button>
            {canStopChild(child) && (
              <Button size="sm" aria-label={label + " 중단"} off={stopping} onClick={stop}>
                중단
              </Button>
            )}
          </>
        )}
      </div>
      {state === "unsure" && (
        <div>시작했는지 확인하지 못했습니다. 작업을 열어 지시가 들어갔는지 보세요. 다시 시작하지 않습니다.</div>
      )}
      {state === "finished" && answer && <div>{shown(answer.split(/\r?\n/, 1)[0]!)}</div>}
      {id && state !== "deleted" && place && <div className={s.note}>{shown(place)}</div>}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

export function ChildrenStrip({
  task,
  children: data,
  onSettings,
}: {
  task: AgentTask;
  children: AgentChildren;
  onSettings?(): void;
}): ReactNode {
  const client = useRpc();
  const { children, link, refused } = data;
  const qc = useQueryClient();
  const active = activeChildren(data);
  const waiting = children.filter((c) => c.state === "waiting");
  const key = waiting.map((c) => c.number + "-" + c.request).join(",");
  const [fold, setFold] = useState({ key, open: !!key });
  if (fold.key !== key) setFold({ key, open: !!key || fold.open });
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState("");
  const stop = async (rows: AgentChild[]) => {
    setStopping(true);
    setError("");
    const results = await Promise.allSettled(rows.map((c) => interruptChild(client, c.task!, c.generation)));
    const failed = results.flatMap((r, i) =>
      r.status === "rejected" ? [shown(childTitle(rows[i]!, children)) + ": " + failure(r.reason)] : [],
    );
    setError(failed.join(" "));
    await qc.invalidateQueries({ queryKey: ["agents.children", { id: task.id }] });
    setStopping(false);
  };
  const missing = data.enabled && !data.budgetUncertain && link === "missing";
  const uncertain = data.budgetUncertain && (data.enabled || children.length > 0);
  if (!children.length && !missing && !refused && !uncertain) return null;
  return (
    <div className={s.strip}>
      {children.length > 0 && (
        <>
          <div className={s.line}>
            <Button
              size="sm"
              variant="ghost"
              aria-live="polite"
              aria-expanded={fold.open}
              onClick={() => setFold({ key, open: !fold.open })}
            >
              맡긴 작업{!data.budgetUncertain && ` ${data.used}/${data.limit} · 실행 중 ${data.running}`}
              {waiting.length > 0 && " · 답을 기다림 " + waiting.length}
            </Button>
            {active.length > 0 && (
              <Button size="sm" off={stopping} onClick={() => stop(active)}>
                모두 중단
              </Button>
            )}
          </div>
          {fold.open &&
            children.map((child) => (
              <ChildLine
                key={child.number}
                child={child}
                label={shown(childTitle(child, children))}
                task={task}
                stopping={stopping}
                stop={() => stop([child])}
              />
            ))}
        </>
      )}
      {error && <p role="alert">{error}</p>}
      {missing && <Missing task={task} />}
      {(refused || uncertain) && (
        <div className={s.line}>
          {uncertain && <span role="status">{budgetWarning}</span>}
          {refused && <span role="status">{refusedText(refused, children)}</span>}
          {onSettings && (
            <Button size="sm" onClick={onSettings}>
              작업 위임 설정
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

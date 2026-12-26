import { type ReactNode, useState } from "react";
import type { AgentChildren, ChildNews } from "../../../rpc/gen/rpc";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button } from "../../../ui";
import { feedOf } from "../chat/feed";
import { shown } from "../chat/unseen";
import { useConversation } from "../chat/useFeed";
import type { AgentTask } from "../model";
import s from "./Children.module.css";
import { addResult, failure, openConversation } from "./childActions";

const endings = { finished: "가 끝났습니다.", failed: "가 실패했습니다.", stopped: "를 중단했습니다." };
export function NewsLine({ task, children: data }: { task: AgentTask; children: AgentChildren }): ReactNode {
  const client = useRpc();
  const running = useConversation(feedOf(client, task.id), (chat) => !!chat.turn);
  const [taken, setTaken] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const news = data.news.filter((n) => !taken.includes(n.id));
  const childOf = (n: ChildNews) => data.children.find((c) => c.number === n.number && c.task === n.task);
  if (running !== false || !news.length) return null;
  const take = async (items: ChildNews[], dismiss = false) => {
    setBusy(true);
    setError("");
    const ids: number[] = [];
    let reason = "";
    try {
      for (const item of items) {
        if (!dismiss) {
          const child = childOf(item);
          const refused = child ? await addResult(client, task, child, item.id) : "지시에 넣을 답이 없습니다.";
          if (refused) {
            reason ||= refused;
            continue;
          }
        }
        ids.push(item.id);
      }
      if (ids.length) {
        await client.call("agents.news_taken", { id: task.id, news: ids });
        setTaken((old) => [...old, ...ids]);
      }
      setError(reason);
    } catch (e) {
      setError(failure(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={s.strip}>
      {news.map((n) => (
        <div key={n.id} className={s.line}>
          <span aria-live="polite">
            ‘{shown(childOf(n)?.name ?? "맡긴 작업")}’{endings[n.what]}
          </span>
          <Button size="sm" disabled={busy} onClick={() => take([n])}>
            지시에 넣기
          </Button>
          <Button size="sm" onClick={() => openConversation(n.task)}>
            열기
          </Button>
          <Button size="sm" disabled={busy} onClick={() => take([n], true)}>
            닫기
          </Button>
        </div>
      ))}
      {news.length > 1 && (
        <Button size="sm" disabled={busy} onClick={() => take(news)}>
          모두 지시에 넣기
        </Button>
      )}
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

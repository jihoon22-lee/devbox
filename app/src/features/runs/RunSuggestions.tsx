import type { RpcError } from "../../rpc/client";
import type { Suggestion } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { ProjectError } from "../projects/ProjectError";
import { visibleTrustText } from "../projects/visibleTrustText";
import s from "./RunsPage.module.css";

export function RunSuggestions({
  items,
  isPending,
  error,
  onRetry,
  onPick,
  onClose,
}: {
  items?: Suggestion[];
  isPending: boolean;
  error: RpcError | null;
  onRetry: () => void;
  onPick: (item: Suggestion) => void;
  onClose: () => void;
}) {
  return (
    <section className={s.suggestions} aria-label="자동 감지 제안">
      <div className={s.toolbar}>
        <h3>자동 감지 제안</h3>
        <Button size="sm" onClick={onClose}>
          닫기
        </Button>
      </div>
      {error && <ProjectError error={error} retry={onRetry} />}
      {isPending && <p role="status">제안 확인 중…</p>}
      {items?.length === 0 && <p>추가할 제안이 없습니다.</p>}
      {items?.map((item) => (
        <div className={s.suggestion} key={`${item.from}:${item.id}`}>
          <strong>{item.id}</strong>
          <span>{item.from}</span>
          <code>{visibleTrustText(item.command)}</code>
          <Button size="sm" onClick={() => onPick(item)}>
            명령 확인 후 추가
          </Button>
        </div>
      ))}
    </section>
  );
}

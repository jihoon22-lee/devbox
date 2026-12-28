import { hashKey } from "@tanstack/react-query";
import { RpcError } from "../../rpc/client";
import type { SavedSearches as SavedList, SearchQuery } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { type MutationIntent, useRpcMutation, useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { useKept, useKeptRef } from "../../workbench/kept";
import { afterSaveRead } from "../saveRecheck";

type Recheck = { intent: MutationIntent; read?: () => SavedList | undefined };

export function SavedSearches({ query, onSelect }: { query?: SearchQuery; onSelect(query: SearchQuery): void }) {
  const { client, qc } = useRpcSession();
  const saved = useRpcQuery("search.saved", {});
  const intent = useKeptRef<MutationIntent | null>("search.saveIntent", null);
  const save = useRpcMutation("search.save", intent);
  const remove = useRpcMutation("search.unsave");
  const [name, setName] = useKept("search.saveName", "");
  // A different search may be saved before the first reply is recovered.
  // Keep the request and its post-save read together, only for unresolved saves.
  const [pending, setPending] = useKept<ReadonlyMap<string, Recheck>>("search.pendingSaves", () => new Map());
  const key = hashKey(["search.save", { name: name.trim(), query }]);
  const previous = pending.get(key);
  const check = previous?.intent.client === client ? previous : undefined;
  const mayStartNew = () => {
    if (client.state !== "ready" || saved.isFetching) return false;
    const data = check?.read?.();
    return (
      !!data && !data.items.some((item) => item.name === name.trim() && hashKey([item.query]) === hashKey([query]))
    );
  };
  const saveError = save.error && hashKey(["search.save", save.variables]) === key ? save.error : null;
  const error = saveError ?? remove.error ?? saved.error;
  const notice = error
    ? messageText(error.code, error.detail, error.diagnosticId)
    : check && messageText(check.read ? "result_unknown" : "connection_lost");
  const busy = save.isPending || remove.isPending;
  // After the await, not a callback of `mutate`: that one is not called once the tab is hidden.
  // Kept: a press after leaving and returning must not save the search twice.
  const saving = useKeptRef("search.saving", false);
  const add = async (found: SearchQuery, newRequest = false) => {
    if (saving.current || busy || !name.trim() || (newRequest && !mayStartNew())) return;
    saving.current = true;
    const sent = name;
    const read = afterSaveRead(qc, "search.saved");
    intent.current = newRequest ? null : (check?.intent ?? null);
    let unresolved: Recheck | undefined;
    try {
      await save.mutateAsync({ name: sent.trim(), query: found });
    } catch (failure) {
      if (intent.current?.ambiguous) {
        const unknown = failure instanceof RpcError && failure.code === "result_unknown";
        unresolved = { intent: intent.current, read: unknown ? read : newRequest ? undefined : check?.read };
      }
      return;
    } finally {
      setPending((all) => {
        if (!unresolved && !all.has(key)) return all;
        const next = new Map(all);
        if (unresolved) next.set(key, unresolved);
        else next.delete(key);
        return next;
      });
      intent.current = null;
      saving.current = false;
    }
    setName((now) => (now === sent ? "" : now));
    void saved.refetch();
  };
  return (
    <section aria-label="저장한 검색">
      <h3>저장한 검색</h3>
      <label>
        검색 이름 <input value={name} maxLength={100} onChange={(event) => setName(event.target.value)} />
      </label>
      <Button
        disabled={!query || !name.trim() || busy}
        onClick={() => {
          if (query) void add(query);
        }}
      >
        검색 저장
      </Button>
      {query && check?.read && (
        <>
          <Button disabled={busy || saved.isFetching || client.state !== "ready"} onClick={() => void saved.refetch()}>
            저장 목록 다시 확인
          </Button>
          {mayStartNew() && (
            <Button disabled={busy} onClick={() => void add(query, true)}>
              새 요청으로 저장
            </Button>
          )}
        </>
      )}
      <ul>
        {saved.data?.items.map((item) => (
          <li key={item.id}>
            <Button onClick={() => onSelect(item.query)}>{item.name}</Button>{" "}
            <Button
              disabled={busy}
              onClick={() => remove.mutate({ id: item.id }, { onSuccess: () => void saved.refetch() })}
            >
              저장 취소: {item.name}
            </Button>
          </li>
        ))}
      </ul>
      {notice && <p role="alert">{notice}</p>}
    </section>
  );
}

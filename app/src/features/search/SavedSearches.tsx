import type { SearchQuery } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { type MutationIntent, useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button } from "../../ui";
import { useKept, useKeptRef } from "../../workbench/kept";
export function SavedSearches({ query, onSelect }: { query?: SearchQuery; onSelect(query: SearchQuery): void }) {
  const saved = useRpcQuery("search.saved", {});
  const intent = useKeptRef<MutationIntent | null>("search.saveIntent", null);
  const save = useRpcMutation("search.save", intent);
  const remove = useRpcMutation("search.unsave");
  const [name, setName] = useKept("search.saveName", "");
  const error = save.error ?? remove.error ?? saved.error;
  const busy = save.isPending || remove.isPending;
  // After the await, not a callback of `mutate`: that one is not called once the tab is hidden.
  // Kept: a press after leaving and returning must not save the search twice.
  const saving = useKeptRef("search.saving", false);
  const add = async (found: SearchQuery) => {
    if (saving.current) return;
    saving.current = true;
    const sent = name;
    try {
      await save.mutateAsync({ name: sent.trim(), query: found });
    } catch {
      return;
    } finally {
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
      {error && <p role="alert">{messageText(error.code, error.detail, error.diagnosticId)}</p>}
    </section>
  );
}

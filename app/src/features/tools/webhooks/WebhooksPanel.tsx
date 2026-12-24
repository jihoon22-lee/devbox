import { useState } from "react";
import type { ResponseRule } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { Button, ConfirmDialog } from "../../../ui";
import { useKept, useKeptRef } from "../../../workbench/kept";
import { useApiTabs } from "../api/store";
import { fixtureToRule } from "./fixtureToRule";
import { ListenerForm } from "./ListenerForm";
import { ReceivedDetail } from "./ReceivedDetail";
import { ReceivedList } from "./ReceivedList";
import { RuleEditor } from "./RuleEditor";
import { toRequest } from "./toRequest";
export function WebhooksPanel({ openApi }: { openApi: () => void }) {
  const [selected, setSelected] = useKept("hook.listener", "");
  const [received, setReceived] = useKept("hook.received", "");
  const [deleting, setDeleting] = useState<string>();
  const [notice, setNotice] = useState("");
  const [preset, setPreset] = useKept<{ key: string; rule: ResponseRule } | undefined>("hook.preset", undefined);
  const listeners = useRpcQuery("webhooks.listeners", {});
  const id = selected || listeners.data?.items[0]?.id || "";
  const listener = listeners.data?.items.find((l) => l.id === id);
  const history = useRpcQuery("webhooks.history", { listenerId: id, before: null, limit: 200 }, { enabled: !!id });
  const detail = useRpcQuery("webhooks.history_get", { id: received }, { enabled: !!received });
  const rules = useRpcQuery("webhooks.rules", { id }, { enabled: !!id });
  useTopicInvalidation("webhooks.received", [["webhooks.history"]]);
  const start = useRpcMutation("webhooks.start");
  const stop = useRpcMutation("webhooks.stop");
  const upsert = useRpcMutation("webhooks.rule_upsert");
  const remove = useRpcMutation("webhooks.rule_delete");
  const fixture = useRpcMutation("webhooks.fixture_save");
  const error =
    listeners.error ||
    history.error ||
    detail.error ||
    rules.error ||
    start.error ||
    stop.error ||
    upsert.error ||
    remove.error ||
    fixture.error;
  // Kept: a press after leaving and returning must not reach the daemon twice.
  const starting = useKeptRef("hook.starting", false);
  const stopping = useKeptRef("hook.stopping", new Set<string>());
  // The lists are read again after the answer, not in a callback of `mutate`: that one is not called
  // when the screen left in between.
  async function startListener(params: { port: number; lan: boolean }, select: boolean) {
    if (starting.current) return;
    starting.current = true;
    try {
      const listener = await start.mutateAsync(params);
      if (select) {
        setSelected(listener.id);
        setReceived("");
        setPreset(undefined);
        setDeleting(undefined);
      }
      void listeners.refetch();
    } catch {
      // Shown from the mutation's own error.
    } finally {
      starting.current = false;
    }
  }
  async function stopListener() {
    const target = id;
    if (stopping.current.has(target)) return;
    stopping.current.add(target);
    try {
      await stop.mutateAsync({ id: target });
      void listeners.refetch();
    } catch {
      // Shown from the mutation's own error.
    } finally {
      stopping.current.delete(target);
    }
  }
  async function saveFixture(name: string) {
    try {
      const saved = await fixture.mutateAsync({ receivedId: received, name });
      setPreset({ key: saved.id, rule: fixtureToRule(saved) });
      setNotice("fixture를 저장했습니다. 아래 응답 규칙 초안을 편집할 수 있습니다.");
    } catch {
      // Shown from the mutation's own error.
    }
  }
  async function removeRule(ruleId: string) {
    try {
      await remove.mutateAsync({ listenerId: id, id: ruleId });
      setDeleting(undefined);
      void rules.refetch();
    } catch {
      // Shown from the mutation's own error.
    }
  }
  function replay() {
    if (!detail.data || !listener) return;
    const draft = toRequest(detail.data, `http://127.0.0.1:${listener.port}`);
    const tabs = useApiTabs.getState();
    const key = tabs.openNew({ kind: "personal" });
    tabs.update(key, {
      draft,
      name: "받은 웹훅",
      notice: "전송 대상을 확인해 주세요. 저장할 때 인증 정보 등 비밀 값은 가려집니다.",
    });
    openApi();
  }
  return (
    <section aria-label="웹훅">
      <h2>웹훅</h2>
      <ListenerForm busy={start.isPending} onStart={(port, lan) => void startListener({ port, lan }, true)} />
      {error && <p role="alert">웹훅 작업에 실패했습니다. 입력과 연결 상태를 확인해 주세요.</p>}
      {notice && <p role="status">{notice}</p>}
      <label>
        리스너{" "}
        <select
          aria-label="리스너"
          value={id}
          onChange={(e) => {
            setSelected(e.target.value);
            setReceived("");
            setPreset(undefined);
            setDeleting(undefined);
          }}
        >
          {listeners.data?.items.map((l) => (
            <option key={l.id} value={l.id}>
              {l.port} · {l.lan ? "LAN" : "이 PC"} · {l.running ? "수신 중" : "중지됨"}
            </option>
          ))}
        </select>
      </label>
      {listener && (
        <>
          <p>{listener.addresses.join(", ")}</p>
          {listener.running ? (
            <Button onClick={() => void stopListener()}>수신 중지</Button>
          ) : (
            <Button onClick={() => void startListener({ port: listener.port, lan: listener.lan }, false)}>
              다시 시작
            </Button>
          )}
          <ReceivedList items={history.data?.items ?? []} select={setReceived} />
          {detail.data && (
            <ReceivedDetail detail={detail.data} onReplay={replay} onFixture={(name) => void saveFixture(name)} />
          )}
          <RuleEditor
            key={preset?.key ?? id}
            scope={preset?.key ?? id}
            initialRule={preset?.rule}
            items={rules.data?.items ?? []}
            onSave={async (rule) => {
              const saved = await upsert.mutateAsync({ listenerId: id, rule });
              void rules.refetch();
              return saved;
            }}
            onDelete={setDeleting}
          />
        </>
      )}
      <ConfirmDialog
        open={!!deleting}
        title="응답 규칙 삭제"
        body="이 규칙을 삭제할까요?"
        confirmLabel="삭제"
        onCancel={() => setDeleting(undefined)}
        onConfirm={() => {
          if (deleting) void removeRule(deleting);
        }}
      />
    </section>
  );
}

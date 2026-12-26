import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { AgentPreset } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button } from "../../ui";
import { shown } from "../agents/chat/unseen";
import { PresetName, useStartText } from "../agents/start/SavePreset";

const asError = (error: unknown) => (error instanceof RpcError ? error : new RpcError("internal"));

/** The start profiles: their names can be changed here, their values where a task is started. */
export function StartPresets() {
  const list = useRpcQuery("agents.presets", {}, { staleTime: 0 });
  const profiles = useRpcQuery("agents.profiles", {});
  const save = useRpcMutation("agents.preset_save");
  const remove = useRpcMutation("agents.preset_delete");
  const text = useStartText(profiles.data?.items);
  const items = list.data?.items;
  const [renaming, setRenaming] = useState<AgentPreset>();
  const [refused, setRefused] = useState<RpcError>();
  const [problem, setProblem] = useState<RpcError>();
  const section = useRef<HTMLElement>(null);
  // The place of a row that was removed: its button had the focus.
  const left = useRef<{ id: string; at: number }>(undefined);
  useEffect(() => {
    const gone = left.current;
    if (!gone || !items || items.some(({ id }) => id === gone.id)) return;
    left.current = undefined;
    if (document.activeElement && document.activeElement !== document.body) return;
    const buttons = section.current?.querySelectorAll<HTMLElement>("[data-remove]") ?? [];
    (buttons[Math.min(gone.at, buttons.length - 1)] ?? section.current?.querySelector("h3"))?.focus();
  }, [items]);
  const rename = async (name: string) => {
    // With what is seen now: the values may have been changed in another window since.
    const row = items?.find(({ id }) => id === renaming?.id);
    if (!row) return setRefused(new RpcError("agents.preset_changed"));
    setRefused(undefined);
    const { id, version, profile, mode, settings } = row;
    try {
      await save.mutateAsync({ id, version, name, profile, mode, settings });
      setRenaming(undefined);
    } catch (error) {
      setRefused(asError(error));
    }
    void list.refetch();
  };
  const drop = async ({ id, version }: AgentPreset, at: number) => {
    if (remove.isPending) return;
    setProblem(undefined);
    try {
      await remove.mutateAsync({ id, version });
      left.current = { id, at };
    } catch (error) {
      setProblem(asError(error));
    }
    void list.refetch();
  };
  const failed = problem ?? list.error;
  return (
    <section ref={section} aria-label="시작 프로필">
      <h3 tabIndex={-1}>시작 프로필</h3>
      {!items && !list.error && <p role="status">시작 프로필을 불러오는 중…</p>}
      {items?.length === 0 && <p>저장한 시작 프로필이 없습니다.</p>}
      {!!items?.length && (
        <ul>
          {items.map((preset, at) => {
            const name = shown(preset.name);
            return (
              <li key={preset.id}>
                <strong>{name}</strong> <span>{text(preset)}</span>{" "}
                <Button
                  size="sm"
                  aria-label={`${name} 이름 바꾸기`}
                  onClick={() => {
                    setRefused(undefined);
                    setRenaming(preset);
                  }}
                >
                  이름 바꾸기
                </Button>{" "}
                <Button
                  size="sm"
                  data-remove=""
                  aria-label={`${name} 지우기`}
                  aria-disabled={remove.isPending || undefined}
                  onClick={() => void drop(preset, at)}
                >
                  지우기
                </Button>
              </li>
            );
          })}
        </ul>
      )}
      <p>
        새 에이전트 작업 창의 [시작 프로필]에서 저장합니다. 값을 바꾸려면 그 창에서 고른 뒤 같은 이름으로 저장하세요.
      </p>
      {failed && (
        <p role="alert">
          {list.error && !problem && "시작 프로필을 불러오지 못했습니다. "}
          {messageText(failed.code, failed.detail, failed.diagnosticId)}
        </p>
      )}
      {list.error && <Button onClick={() => void list.refetch()}>다시 시도</Button>}
      {renaming && (
        <PresetName
          title="시작 프로필 이름 바꾸기"
          confirm="이름 바꾸기"
          initial={renaming.name}
          busy={save.isPending}
          problem={refused}
          onSubmit={(name) => void rename(name)}
          onClose={() => setRenaming(undefined)}
        />
      )}
    </section>
  );
}

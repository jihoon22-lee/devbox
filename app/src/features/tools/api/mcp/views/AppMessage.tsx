import { useLayoutEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../../../rpc/query";
import { useRpcSession } from "../../../../../rpc/RpcProvider";
import { Button } from "../../../../../ui";
import { composing } from "../../../../../workbench/input";
import { confirmDraft, type Preview, previewDraft } from "../../../../agents/structured/draft";
import { visibleTrustText as show } from "../../../../projects/visibleTrustText";
import s from "./View.module.css";

export function AppMessage({
  text,
  live,
  decide,
}: {
  text: string;
  live: () => boolean;
  decide: (allow: boolean) => void;
}) {
  const { client, state } = useRpcSession();
  const list = useRpcQuery("agents.list", { includeClosedHours: 24 }, { refetchOnMount: "always" });
  const chats = list.data?.items.filter((t) => t.mode === "chat" && t.chat && t.state !== "closed") ?? [];
  const [id, choose] = useState("");
  const target = chats.find((t) => t.id === id);
  const [checked, set] = useState<Preview>();
  const [busy, setBusy] = useState(false);
  const [issue, say] = useState("");
  const lock = useRef(false);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const current = () => mounted.current && live() && !composing();
  const allowed = !busy && state === "ready" && !list.isError && !list.isFetching && !!target?.chat;
  const input = JSON.stringify({ source: "MCP 앱에서 제안한 메시지", content: text });
  async function review() {
    if (!allowed || lock.current || !target?.chat || !current()) return;
    lock.current = true;
    setBusy(true);
    say("");
    try {
      if (checked) {
        const status = await confirmDraft(client, checked, input, current);
        if (status === "added" && current()) {
          decide(true);
          return;
        }
        if (current()) {
          set(undefined);
          say("초안 또는 대상이 바뀌었습니다. 다시 확인하세요.");
        }
      } else {
        const preview = await previewDraft(
          client,
          { id, generation: target.chat.generation, workdir: target.workdir },
          input,
        );
        if (current()) set(preview);
      }
    } catch {
      if (current()) {
        set(undefined);
        say("대화, 입력 크기와 비밀 가림 상태를 확인하세요.");
      }
    } finally {
      lock.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  return (
    <section className={s.review} aria-label="대화 초안 제안">
      <h3>앱이 대화에 추가할 메시지를 제안했습니다</h3>
      <p>선택한 대화에 초안으로만 추가합니다. 기존 지시는 유지되며 모델 호출은 직접 시작합니다.</p>
      {checked ? (
        <>
          <p>
            {show(checked.title)} · {show(checked.profile)} · {show(checked.permission)}
          </p>
          <p>
            {show(checked.target.workdir)} · 가린 곳 {checked.count}개
          </p>
          <pre>{checked.text}</pre>
          <Button disabled={busy} onClick={() => set(undefined)}>
            대화 다시 선택
          </Button>
        </>
      ) : (
        <>
          <p>
            제안한 메시지 {text.length.toLocaleString("ko-KR")}자 · 대화를 선택하면 비밀 값을 가린 내용을 미리 볼 수
            있습니다.
          </p>
          <label>
            초안을 받을 대화
            <select value={id} onChange={(e) => choose(e.target.value)} disabled={busy}>
              <option value="">대화 선택</option>
              {chats.map((t) => (
                <option key={t.id} value={t.id}>
                  {show(t.title)} · {show(t.profile)} · {show(t.workdir)}
                </option>
              ))}
            </select>
          </label>
          {list.isError ? (
            <p role="alert">대화를 조회하지 못했습니다.</p>
          ) : list.data && !chats.length ? (
            <p>열려 있는 대화가 없습니다.</p>
          ) : null}
        </>
      )}
      {issue && <p role="alert">{issue}</p>}
      <div className={s.controls}>
        <Button
          disabled={busy}
          onClick={() => {
            if (current()) decide(false);
          }}
        >
          거절
        </Button>
        <Button variant="primary" disabled={!allowed} onClick={() => void review()}>
          {checked ? "검토한 내용만 초안에 추가" : "초안 미리 보기"}
        </Button>
      </div>
    </section>
  );
}

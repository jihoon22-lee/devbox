import { useLayoutEffect, useRef, useState } from "react";
import type { ExternalTask } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import { composing } from "../../workbench/input";
import { confirmDraft, type Preview, previewDraft } from "../agents/structured/draft";
import s from "./Connections.module.css";
import { show } from "./model";
import type { Action } from "./useConnections";

export function Collect({
  source,
  text,
  origin,
  action,
  close,
}: {
  source: ExternalTask;
  text: string;
  origin: string | null;
  action: Action;
  close: () => void;
}) {
  const { client, busy, online, act, say } = action;
  const [prepared, set] = useState<Preview>();
  const [notice, notify] = useState("");
  const active = useRef(false);
  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const selected = JSON.stringify({ source: "선택한 외부 결과", content: text });
  async function recheck() {
    const welcome = client.welcomeCount;
    const now = await client.call("connections.task", { connection: source.header.connection, task: source.header.id });
    if (
      JSON.stringify(source) !== JSON.stringify(now) ||
      !active.current ||
      client.welcomeCount !== welcome ||
      composing()
    ) {
      throw new Error("content changed");
    }
  }
  function copy() {
    const welcome = client.welcomeCount;
    void act(
      async () => {
        await recheck();
        if (!active.current || client.welcomeCount !== welcome || composing()) throw new Error("changed");
        await navigator.clipboard.writeText(text);
      },
      () => notify("선택한 원문을 복사했습니다."),
    );
  }
  function prepare() {
    if (!origin) return;
    void act(
      async () => {
        await recheck();
        const t = await client.call("agents.get", { id: origin });
        if (t.id !== origin || t.mode !== "chat" || !t.chat || t.state === "closed") return null;
        return previewDraft(client, { id: origin, generation: t.chat.generation, workdir: t.workdir }, selected);
      },
      (p) => {
        if (p) set(p);
        else notify("열려 있는 대화에서만 초안에 추가할 수 있습니다.");
      },
    );
  }
  function append() {
    if (!prepared) return;
    void act(
      async () => {
        await recheck();
        return confirmDraft(client, prepared, selected, () => active.current && !composing());
      },
      (result) => {
        set(undefined);
        if (result === "added") {
          close();
          say("선택한 내용만 초안 뒤에 추가했습니다. 전송 전 검토하세요.");
        } else notify("초안이 바뀌었거나 너무 깁니다. 다시 확인하세요.");
      },
    );
  }
  return (
    <section className={s.card} aria-label="가져온 내용">
      <h3>선택한 외부 결과</h3>
      <p>외부에서 받은 글입니다. 실행하거나 전달할 지시가 섞였는지 확인하세요.</p>
      {prepared ? (
        <>
          <p>
            기존 초안 뒤에 추가 · {show(prepared.title)} · {show(prepared.profile)} · {show(prepared.permission)}
          </p>
          <p>
            {show(prepared.target.workdir)} · 가린 곳 {prepared.count}개
          </p>
          <pre>{prepared.text}</pre>
          <Button disabled={busy || !online} onClick={append}>
            이 내용만 초안에 추가
          </Button>
          <Button disabled={busy} onClick={() => set(undefined)}>
            선택한 원문 보기
          </Button>
        </>
      ) : (
        <>
          <pre>{show(text)}</pre>
          <div className={s.line}>
            <Button disabled={busy || !online} onClick={copy}>
              선택한 원문 복사
            </Button>
            {origin && (
              <Button disabled={busy || !online} onClick={prepare}>
                초안에 추가할 내용 확인
              </Button>
            )}
          </div>
        </>
      )}
      {notice && <p role="status">{notice}</p>}
      <Button disabled={busy} onClick={close}>
        결과로 돌아가기
      </Button>
    </section>
  );
}

import { useEffect, useRef, useState } from "react";
import { Button, Dialog } from "../../../../../ui";
import { composing } from "../../../../../workbench/input";
import { visibleTrustText as show, visibleTrustNote } from "../../../../projects/visibleTrustText";
import { AppMessage } from "./AppMessage";
import { ViewHost, type ViewState } from "./host";
import type { ViewSession } from "./link";
import { nativeWindow } from "./native";
import type { Source } from "./protocol";
import s from "./View.module.css";

interface Props {
  link: ViewSession;
  source: Source;
  server: string;
  target: string;
  dismiss: () => void;
}

export default function AppDialog({ link, source, server, target, dismiss }: Props) {
  const host = useRef<ViewHost | undefined>(undefined);
  const [state, showState] = useState<ViewState>({ phase: "opening" });
  const { phase, prompt, uncertain, busy } = state;
  useEffect(() => {
    let active = true;
    const controller = new ViewHost(link, nativeWindow(), source, (s) => {
      if (active) showState(s);
    });
    host.current = controller;
    // The development mount probe must not create a second native window.
    queueMicrotask(() => {
      if (active) controller.start();
    });
    return () => {
      active = false;
      host.current = undefined;
      controller.dispose();
    };
  }, [source, link]);
  const close = () => {
    if (composing()) return;
    if (phase === "closed" || phase === "failed") dismiss();
    else host.current?.close();
  };
  useEffect(() => {
    if (phase === "closed" && !uncertain) dismiss();
  }, [phase, uncertain, dismiss]);
  const decide = (allow: boolean) => {
    if (prompt && !composing()) host.current?.decide(prompt, allow);
  };
  return (
    <Dialog
      title="MCP 앱"
      open
      width={680}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <Button disabled={phase === "closing"} onClick={close}>
          원래 결과로 돌아가기
        </Button>
      }
    >
      <div className={s.stack}>
        <section className={s.info} aria-label="연결한 서버">
          <h2>{show(server)}</h2>
          <p>{show(target)}</p>
          <p>
            시작 도구 {show(source.tool)} · {show(source.uri)}
          </p>
        </section>
        {phase === "opening" && <p role="status">격리된 화면을 여는 중…</p>}
        {phase === "closing" && <p role="status">화면을 닫는 중…</p>}
        {phase === "ready" && !prompt && (
          <p>외부 앱은 별도 화면에서 동작합니다. 추가 도구 호출은 이 창에서 확인합니다.</p>
        )}
        {busy && (
          <div className={s.controls}>
            <span role="status">서버 응답 확인 중…</span>
            <Button onClick={() => host.current?.cancel()}>응답 대기 취소</Button>
          </div>
        )}
        {state.notice && <p role="alert">{state.notice}</p>}
        {uncertain && (
          <p role="alert">서버가 도구를 이미 실행했을 수 있습니다. 다시 보내지 않았습니다. 원래 결과에서 확인하세요.</p>
        )}
        {prompt?.kind === "tool" && (
          <section className={s.review} aria-label="추가 도구 호출 확인">
            <h3>외부 화면이 이 도구를 호출하려고 합니다</h3>
            <strong>{show(prompt.name)}</strong>
            <p>{visibleTrustNote}</p>
            <pre dir="ltr">{show(prompt.argumentsJson)}</pre>
            <p>위 서버에서 이 인자로 한 번 실행합니다. 파일 변경이나 외부 전송이 발생할 수 있습니다.</p>
            <div className={s.controls}>
              <Button onClick={() => decide(false)}>거절</Button>
              <Button variant="primary" onClick={() => decide(true)}>
                이 요청 한 번 허용
              </Button>
            </div>
          </section>
        )}
        {prompt?.kind === "message" && (
          <AppMessage text={prompt.text} live={() => host.current?.active(prompt) === true} decide={decide} />
        )}
      </div>
    </Dialog>
  );
}

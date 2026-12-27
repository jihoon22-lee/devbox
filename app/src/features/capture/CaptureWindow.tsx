import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useLayoutEffect, useState } from "react";
import { useStore } from "zustand";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button } from "../../ui";
import { useCaptureSession } from "./CaptureSession";
import { captureKey, hideCapture, saveCaptureDraft, submitCapture } from "./capture";

export function CaptureWindow() {
  const { state } = useRpcSession();
  const append = useRpcMutation("notes.append");
  const session = useCaptureSession();
  const { text, input, busy, frozen } = useStore(session);
  const disabled = busy || frozen !== null || text === null;
  const [error, setError] = useState<string>();
  const [ready, setReady] = useState(false);
  const change = (value: string) => {
    if (!session.getState().change(value))
      setError("임시 내용을 보관하지 못했습니다. 이 창을 닫지 말고 저장해 주세요.");
  };
  useLayoutEffect(() => {
    let live = true;
    let frame = 0;
    let off: (() => void) | undefined;
    let offFocus: (() => void) | undefined;
    const native = "__TAURI_INTERNALS__" in window;
    const active = () => live && document.visibilityState !== "hidden" && (!native || document.hasFocus());
    const shown = () => {
      cancelAnimationFrame(frame);
      if (!active()) return;
      // A cold open can precede listener registration. Focus on commit so the
      // first key reaches the field, without focusing a preloaded WebView.
      input.current?.focus();
      frame = requestAnimationFrame(() => {
        if (!active()) return;
        setReady(true);
        frame = requestAnimationFrame(() => {
          if (native && active()) void invoke("capture_ready").catch(() => {});
        });
      });
    };
    document.addEventListener("visibilitychange", shown);
    if (native) {
      window.addEventListener("focus", shown);
      void getCurrentWindow()
        .onFocusChanged((event) => {
          if (event.payload) shown();
        })
        .then((stop) => {
          if (live) offFocus = stop;
          else stop();
        })
        .catch(() => {});
      void listen("capture://show", shown)
        .then((stop) => {
          if (live) off = stop;
          else stop();
        })
        .catch(() => {});
    }
    shown();
    return () => {
      live = false;
      cancelAnimationFrame(frame);
      off?.();
      offFocus?.();
      window.removeEventListener("focus", shown);
      document.removeEventListener("visibilitychange", shown);
    };
  }, [input]);
  const hide = async () => {
    if (text === null || !saveCaptureDraft(text)) {
      setError("임시 내용을 보관하지 못했습니다. 이 창을 닫지 말고 저장해 주세요.");
      return;
    }
    try {
      await hideCapture();
    } catch {
      setError("빠른 캡처 창을 숨기지 못했습니다.");
    }
  };
  const submit = async () => {
    const current = session.getState();
    if (current.busy || current.composing || current.frozen !== null || !current.text?.trim() || state !== "ready")
      return;
    session.setState({ busy: true });
    setError(undefined);
    try {
      await submitCapture(
        current.text,
        append.mutateAsync,
        hideCapture,
        change,
        () => session.getState().revision === current.revision,
      );
    } catch (failure) {
      const e = failure instanceof RpcError ? failure : new RpcError("internal");
      setError(messageText(e.code, e.detail, e.diagnosticId));
    } finally {
      session.setState({ busy: false });
    }
  };
  return (
    <main
      data-capture-ready={ready ? "true" : "false"}
      style={{ padding: "var(--space-4)", height: "100%", overflow: "auto", boxSizing: "border-box" }}
    >
      <header data-tauri-drag-region>빠른 캡처</header>
      <textarea
        ref={input}
        aria-label="캡처할 내용"
        rows={4}
        value={text ?? ""}
        disabled={disabled}
        onCompositionStart={() => session.setState({ composing: true })}
        onCompositionEnd={() => session.setState({ composing: false })}
        onChange={(event) => change(event.currentTarget.value)}
        style={{ width: "100%", resize: "none" }}
        onKeyDown={(event) => {
          const action = captureKey({
            key: event.key,
            shiftKey: event.shiftKey,
            isComposing: event.nativeEvent.isComposing,
            keyCode: event.keyCode,
          });
          if (action === "none") return;
          event.preventDefault();
          if (event.repeat || disabled || session.getState().composing) return;
          if (action === "hide") void hide();
          else void submit();
        }}
      />
      <p>Enter로 저장 · Shift+Enter로 줄바꿈 · Esc로 숨기기</p>
      <Button disabled={disabled || state !== "ready" || !text?.trim()} onClick={() => void submit()}>
        {busy ? "저장 중…" : "저장"}
      </Button>
      {frozen !== null && <p role="status">앱 종료를 준비하는 동안에는 입력할 수 없습니다.</p>}
      {text === null && <p role="alert">빠른 캡처 초안을 읽지 못했습니다. 다시 확인하고 있습니다.</p>}
      {state !== "ready" && <p role="status">데몬에 연결되면 저장할 수 있습니다. 입력한 내용은 유지됩니다.</p>}
      {error && <p role="alert">{error}</p>}
    </main>
  );
}

import { useRef, useState } from "react";
import { useStore } from "zustand";
import { RpcError } from "../../rpc/client";
import type { CaptureStatus } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { type MutationIntent, useRpcMutation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { textHash } from "../../rpc/textHash";
import type { createCaptureSession } from "./CaptureSession";
import { captureReply, hideCapture, submitCapture } from "./capture";

const REVIEW_KEY = "devbox.capture.unconfirmed";

// Match the captured lines. The daemon removes trailing line endings.
function key(value: string) {
  let end = value.length;
  while (end && (value[end - 1] === "\r" || value[end - 1] === "\n")) end--;
  return textHash(value.slice(0, end).replaceAll("\r\n", "\n"));
}

/** Keep only fingerprints in this window's session. They can require a check,
 * never authorize a write or identify which request succeeded. */
function captureHolds() {
  let pending: Set<string>;
  try {
    const raw = JSON.parse(sessionStorage.getItem(REVIEW_KEY) ?? "[]");
    pending = new Set(Array.isArray(raw) && raw.every((item) => typeof item === "string") ? raw : ["*"]);
  } catch {
    pending = new Set(["*"]);
  }
  return {
    has: (value: string) => pending.has("*") || (pending.size > 0 && pending.has(key(value))),
    update(value: string, held: boolean) {
      if (held) pending.add(key(value));
      else pending.delete(key(value));
      try {
        if (pending.size) sessionStorage.setItem(REVIEW_KEY, JSON.stringify([...pending]));
        else sessionStorage.removeItem(REVIEW_KEY);
      } catch {
        // Keep checking in memory while the user saves a draft from a full store.
      }
    },
  };
}

type Checked = {
  status: CaptureStatus;
  welcome: number;
  daemon?: string;
  revision: number;
  armed?: boolean;
};

export function useCaptureSave(session: ReturnType<typeof createCaptureSession>) {
  const { client } = useRpcSession();
  const intent = useRef<MutationIntent | null>(null);
  const append = useRpcMutation("notes.append", intent);
  const { text, revision, busy } = useStore(session);
  const [pending] = useState(captureHolds);
  const [error, setError] = useState<string>();
  const [lost, setLost] = useState<{ text: string; separate: boolean }>();
  const [checked, setChecked] = useState<Checked>();
  const currentCheck = (version: number) =>
    checked?.revision === version &&
    checked.welcome === client.welcomeCount &&
    checked.daemon === client.daemonId &&
    client.state === "ready"
      ? checked
      : undefined;
  const canLookUp = (value: string) => lost?.text === value && !!intent.current?.ambiguous;
  const lookup = !!text && canLookUp(text);
  const reviewing = !busy && !!text && pending.has(text) && !currentCheck(revision)?.armed;
  const inspected = reviewing ? currentCheck(revision)?.status : undefined;

  const inspect = async (value: string, version: number) => {
    const welcome = client.welcomeCount,
      daemon = client.daemonId;
    setChecked(undefined);
    setLost(undefined);
    const abort = new AbortController();
    const status = await captureReply(
      client
        .call("notes.capture_status", { text: value }, { signal: abort.signal })
        .catch((e: unknown) => (e instanceof RpcError ? e : new RpcError("internal"))),
    );
    if (!status) abort.abort();
    if (session.getState().revision !== version) return;
    if (!status || status instanceof RpcError) {
      const reason = status ? messageText(status.code, status.detail, status.diagnosticId) : "잠시 뒤 다시 확인하세요.";
      setError(`받은 글 노트를 읽지 못했습니다. ${reason}`);
    } else setChecked({ status, welcome, daemon, revision: version });
  };
  const arm = () => {
    const now = session.getState();
    const check = currentCheck(now.revision);
    if (!check || now.busy || now.composing || now.frozen !== null) return;
    // The next press still needs this same connection and unchanged draft.
    setChecked({ ...check, armed: true });
    setError(undefined);
    now.input.current?.focus();
  };
  const change = (value: string) => {
    setChecked(undefined);
    setError(undefined);
    if (!session.getState().change(value))
      setError("임시 내용을 보관하지 못했습니다. 이 창을 닫지 말고 저장해 주세요.");
  };

  const submit = async () => {
    const now = session.getState();
    const { text: value, revision: version } = now;
    if (now.busy || now.composing || now.frozen !== null || !value?.trim() || client.state !== "ready") return;
    session.setState({ busy: true });
    setError(undefined);
    const resubmitting = currentCheck(version)?.armed;
    // A lookup of a newer write says nothing about an earlier, unresolved copy.
    const separate = !!resubmitting || (canLookUp(value) && !!lost?.separate);
    const prior = pending.has(value);
    try {
      if (prior && !resubmitting && !canLookUp(value)) {
        await inspect(value, version);
        return;
      }
      if (resubmitting) append.reset();
      setChecked(undefined);
      setLost(undefined);
      pending.update(value, true);
      await submitCapture(
        value,
        append.mutateAsync,
        hideCapture,
        (empty) => {
          change(empty);
          pending.update(value, false);
        },
        () => session.getState().revision === version,
      );
    } catch (failure) {
      const e = failure instanceof RpcError ? failure : new RpcError("internal");
      if (session.getState().revision !== version) {
        setError(messageText(e.code, e.detail, e.diagnosticId));
        return;
      }
      // A late rewrite acknowledgement or failed index refresh can follow a successful write.
      if (e.code === "connection_lost" && intent.current?.ambiguous) setLost({ text: value, separate });
      else if (
        e.code === "notes.open_unsaved" ||
        e.code === "internal" ||
        e.code === "cancelled" ||
        e.code === "result_unknown" ||
        intent.current?.ambiguous
      ) {
        await inspect(value, version);
        return;
      } else if (!separate) pending.update(value, false);
      setError(messageText(e.code, e.detail, e.diagnosticId));
    } finally {
      session.setState({ busy: false });
    }
  };
  return { submit, change, reviewing, lookup, inspected, arm, error, setError };
}

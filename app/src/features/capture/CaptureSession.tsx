import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import { flushSync } from "react-dom";
import { createStore } from "zustand/vanilla";
import { type CaptureDraft, captureReply, readCaptureDraft, reportCaptureDraft, saveCaptureDraft } from "./capture";

const CAPTURE = "popout-capture-main";

export function createCaptureSession(initial = readCaptureDraft()) {
  return createStore<{
    text: string | null;
    revision: number;
    busy: boolean;
    composing: boolean;
    frozen: number | null;
    input: { current: HTMLTextAreaElement | null };
    change(text: string): boolean;
  }>((set) => ({
    text: initial,
    revision: 0,
    busy: false,
    composing: false,
    frozen: null,
    input: { current: null },
    change(text) {
      set((state) => ({ text, revision: state.revision + 1 }));
      return saveCaptureDraft(text);
    },
  }));
}

type Session = ReturnType<typeof createCaptureSession>;
const Context = createContext<Session | null>(null);

export function useCaptureSession() {
  const shared = useContext(Context);
  // A browser preview has no native lifecycle.
  const [session] = useState(() => shared ?? createCaptureSession(readCaptureDraft() ?? ""));
  return session;
}

/** Own the draft before the daemon connects, and across remounts of its RPC session. */
export function NativeCaptureSession({ children }: { children: ReactNode }) {
  const [session] = useState(() => (getCurrentWindow().label === CAPTURE ? createCaptureSession() : null));
  useEffect(() => {
    if (session) return guardCapture(session);
  }, [session]);
  return <Context.Provider value={session}>{children}</Context.Provider>;
}

export function guardCapture(session: Session) {
  let stopped = false;
  let lease: number | undefined;
  let latestRound = 0;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let verify: ReturnType<typeof setTimeout> | undefined;
  const offs: (() => void)[] = [];

  function snapshot(id: number): CaptureDraft {
    const { text, revision } = session.getState();
    return { lease: id, revision, hasDraft: text?.trim() !== "" };
  }
  async function report() {
    if (stopped || lease === undefined) return false;
    clearTimeout(retry);
    if (session.getState().text === null) session.setState({ text: readCaptureDraft() });
    const draft = snapshot(lease);
    const sent = session.getState().text === null ? undefined : await reportCaptureDraft(draft);
    if (stopped || draft.lease !== lease || draft.revision !== session.getState().revision) return false;
    // A negative native reply means this lease is no longer current. A transport error
    // only needs a fresh report, including for an idle hidden window.
    if (sent === false) retry = setTimeout(claim, 1000);
    else if (sent !== true) retry = setTimeout(report, 1000);
    return sent === true;
  }

  function cancel(round: number) {
    latestRound = Math.max(latestRound, round);
    if (session.getState().frozen !== round) return;
    clearTimeout(verify);
    session.setState({ frozen: null });
  }
  async function answer(round: number, capture: CaptureDraft, safe: boolean) {
    const accepted = await captureReply(
      invoke<boolean>("quit_prepared", {
        round,
        lease: capture.lease,
        safe,
        capture,
      }),
    );
    if (stopped || session.getState().frozen !== round) return;
    if (accepted === false) {
      cancel(round);
      return;
    }
    if (session.getState().revision !== capture.revision) return;
    clearTimeout(verify);
    // A lost ACK reply is ambiguous. Revoke it before editing again. If only a rollback
    // event went missing, native will reject a later ACK for the expired round.
    const confirmed = accepted === true && safe;
    verify = setTimeout(() => void answer(round, capture, confirmed), confirmed ? 30_000 : 1000);
  }
  async function prepare(round: number) {
    if (lease === undefined || round <= latestRound) return;
    latestRound = round;
    const { text, busy, composing, input, change } = session.getState();
    const unreported = input.current && input.current.value !== text;
    if (unreported && text !== null && !composing && input.current) change(input.current.value);
    const capture = snapshot(lease);
    if (busy || composing || unreported || text === null) {
      await answer(round, capture, false);
      return;
    }
    // The input must already be disabled when native sees the ACK, including in a hidden window.
    flushSync(() => session.setState({ frozen: round }));
    const sent = await report();
    if (stopped || session.getState().frozen !== round) return;
    await answer(round, capture, sent && capture.revision === session.getState().revision);
  }
  const unsubscribe = session.subscribe((next, previous) => {
    const changed = next.revision !== previous.revision;
    if (next.frozen !== null && lease !== undefined && (changed || next.composing || next.busy)) {
      // A delayed input after disabling the control invalidates the ACK independently
      // of whether native receives the edit report.
      clearTimeout(verify);
      void answer(next.frozen, snapshot(lease), false);
    }
    if (changed) void report();
  });
  function release(id: number) {
    void invoke("quit_window_not_ready", { lease: id }).catch(() => {});
    // An old request can arrive at native after our retry, superseding its lease.
    if (!stopped && lease !== undefined && id > lease) {
      clearTimeout(retry);
      retry = setTimeout(claim, 1000);
    }
  }
  async function claim() {
    if (stopped) return;
    lease = undefined;
    const id = await captureReply(invoke<number>("quit_window_ready"), release);
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0) {
      if (!stopped) retry = setTimeout(claim, 1000);
      return;
    }
    if (stopped) {
      release(id);
      return;
    }
    lease = id;
    void report();
  }
  async function register() {
    try {
      for (const [name, receive] of [
        ["devbox://prepare-quit", prepare],
        ["devbox://cancel-quit", cancel],
      ] as const) {
        const off = await captureReply(
          listen<number>(
            name,
            ({ payload }) => {
              if (!stopped && Number.isSafeInteger(payload) && payload > 0) void receive(payload);
            },
            { target: CAPTURE },
          ),
          (unlisten) => unlisten(),
        );
        if (!off) throw new Error("capture listener unavailable");
        if (stopped) {
          off();
          return;
        }
        offs.push(off);
      }
      void claim();
    } catch {
      for (const off of offs.splice(0)) off();
      if (!stopped) retry = setTimeout(register, 1000);
    }
  }
  void register();
  return () => {
    stopped = true;
    unsubscribe();
    clearTimeout(retry);
    clearTimeout(verify);
    for (const off of offs) off();
    if (lease !== undefined) release(lease);
  };
}

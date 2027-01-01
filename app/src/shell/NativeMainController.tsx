import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useRef, useState } from "react";
import { type CaptureDraft, captureReply } from "../features/capture/capture";
import { appPreferences, isNative, markAutostartAsked, setAutostart } from "../features/settings/nativePreferences";
import { Button } from "../ui";
import { sameAutomation } from "./automationStatus";
import { FirstRun } from "./FirstRun";
import { useNativeRuntime } from "./nativeRuntime";
import { QuitConfirmation, type QuitReasons } from "./QuitConfirmation";

async function readCapture(): Promise<CaptureDraft | null> {
  const draft = await captureReply(invoke<CaptureDraft>("capture_has_draft"));
  return draft &&
    Number.isSafeInteger(draft.lease) &&
    draft.lease >= 0 &&
    Number.isSafeInteger(draft.revision) &&
    draft.revision >= 0 &&
    typeof draft.hasDraft === "boolean"
    ? draft
    : null;
}

// Full quit remains available when the daemon is down. A late response
// issued by a replaced session cannot stand in for a new session's counts.
async function readAutomaticWork() {
  const read = useNativeRuntime.getState().readAutomation;
  if (!read) return null;
  const result = await captureReply(read());
  return useNativeRuntime.getState().readAutomation === read ? (result ?? null) : null;
}

function unchangedCapture(before: CaptureDraft, current: CaptureDraft) {
  if (before.hasDraft !== current.hasDraft || before.revision !== current.revision) return false;
  if (before.lease === current.lease) return true;
  // A missing window has lease zero. Its first registration may finish during
  // confirmation. Only an untouched empty session can take over that decision.
  return before.lease === 0 && current.lease > 0 && current.revision === 0 && !current.hasDraft;
}

/** Mount outside ConnectionGate so tray quit is always available, including startup failures. */
export function NativeMainController({ ready }: { ready: boolean }) {
  const [main] = useState(() => isNative() && getCurrentWindow().label === "main");
  const [firstRun, setFirstRun] = useState(false);
  const [quit, setQuit] = useState<QuitReasons | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [busy, setBusy] = useState<"checking" | "committing">();
  const firstRunChecked = useRef(false);
  const request = useRef<{ checking: boolean; committing: boolean } | undefined>(undefined);
  const dismiss = useCallback(() => {
    if (request.current?.committing) return;
    request.current = undefined;
    setBusy(undefined);
    setQuit(undefined);
  }, []);
  const exit = async () => {
    const own = request.current;
    if (!quit || !own || own.checking || own.committing) return;
    own.checking = true;
    setBusy("checking");
    setError(null);
    try {
      const [capture, automation] = await Promise.all([readCapture(), readAutomaticWork()]);
      if (request.current !== own) return;
      const expected = quit.capture;
      const changed = !!capture && !!expected && !unchangedCapture(expected, capture);
      const automaticChanged = !sameAutomation(quit.automation, automation);
      if (!capture || !expected || changed || automaticChanged) {
        setQuit({ tasks: quit.tasks, capture, changed, automation, automaticChanged });
        return;
      }
      own.committing = true;
      setBusy("committing");
      await invoke("quit_app", { capture });
    } catch {
      setQuit({ tasks: quit.tasks, capture: null, failed: true, automation: quit.automation });
    } finally {
      own.checking = false;
      own.committing = false;
      if (request.current === own) setBusy(undefined);
    }
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: attempt explicitly retries native listener registration.
  useEffect(() => {
    if (!main) return;
    let cancelled = false;
    let lease: number | undefined;
    const cleanups: (() => void)[] = [];
    const requestQuit = async () => {
      if (request.current) return;
      const own = { checking: false, committing: false };
      request.current = own;
      const [capture, automation] = await Promise.all([readCapture(), readAutomaticWork()]);
      if (cancelled || request.current !== own) return;
      const snapshot = useNativeRuntime.getState();
      const tasks = snapshot.snapshotCurrent || (snapshot.openTasks ?? 0) > 0 ? snapshot.openTasks : null;
      setFirstRun(false);
      setQuit({ tasks, capture, automation });
    };
    void (async () => {
      try {
        for (const [name, receive] of [
          [
            "devbox://palette",
            (payload: { traceId?: unknown } | null) =>
              useNativeRuntime
                .getState()
                .push(
                  typeof payload?.traceId === "number"
                    ? { kind: "palette", traceId: payload.traceId }
                    : { kind: "palette" },
                ),
          ],
          [
            "devbox://bottom-terminal",
            (payload: { wasFocused: boolean }) =>
              useNativeRuntime.getState().push({ kind: "bottom-terminal", wasFocused: payload.wasFocused === true }),
          ],
          ["devbox://quit", () => void requestQuit()],
        ] as const) {
          const off = await listen<{ wasFocused: boolean }>(name, (event) => {
            if (!cancelled) receive(event.payload);
          });
          if (cancelled) {
            off();
            return;
          }
          cleanups.push(off);
        }
        lease = await invoke<number>("app_intents_ready");
        if (cancelled && lease !== undefined) void invoke("app_intents_not_ready", { leaseId: lease }).catch(() => {});
      } catch {
        if (!cancelled) setError("트레이 명령을 준비하지 못했습니다. 앱을 다시 여세요.");
      }
    })();
    return () => {
      cancelled = true;
      request.current = undefined;
      cleanups.forEach((off) => off());
      if (lease !== undefined) void invoke("app_intents_not_ready", { leaseId: lease }).catch(() => {});
    };
  }, [main, attempt]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: attempt explicitly retries the native preference read.
  useEffect(() => {
    if (!main || !ready || firstRunChecked.current) return;
    setError(null);
    let cancelled = false;
    void appPreferences()
      .then((preferences) => {
        if (cancelled) return;
        firstRunChecked.current = true;
        if (preferences && !preferences.autostartAsked) setFirstRun(true);
      })
      .catch(() => {
        if (!cancelled) setError("앱 설정을 확인하지 못했습니다.");
      });
    return () => {
      cancelled = true;
    };
  }, [main, ready, attempt]);
  if (!main) return null;
  return (
    <>
      {error && (
        <p role="alert">
          {error}
          <Button
            onClick={() => {
              setError(null);
              setAttempt((value) => value + 1);
            }}
          >
            다시 시도
          </Button>
        </p>
      )}
      {firstRun && quit === undefined && (
        <FirstRun
          onCancel={() => {
            setFirstRun(false);
            void markAutostartAsked().catch(() => {
              // Nothing was saved, so [다시 시도] reads the settings again and asks again.
              firstRunChecked.current = false;
              setError("첫 실행 선택을 저장하지 못했습니다. [다시 시도]를 누르면 선택 창을 다시 엽니다.");
            });
          }}
          onDone={async ({ autostart }) => {
            await setAutostart(autostart, true);
            setFirstRun(false);
          }}
        />
      )}
      <QuitConfirmation
        reasons={quit}
        busy={busy}
        onCancel={dismiss}
        onOpenCapture={() => {
          if (request.current?.checking) return;
          dismiss();
          // Native logs a failure to show the window, as for the tray item; nothing quits either way.
          void invoke("capture_open").catch(() => {});
        }}
        onConfirm={() => void exit()}
      />
    </>
  );
}

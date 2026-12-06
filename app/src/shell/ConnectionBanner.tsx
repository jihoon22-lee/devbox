import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { openSettings } from "../features/settings/open";
import { useConnection } from "../rpc/connection";
import { Banner, Button } from "../ui";

/** 01-design §6.5: the banner offers [다시 시도] after this many failed attempts. */
const ATTEMPTS = 5;
const hhmm = (ms?: number) =>
  ms ? new Date(ms).toLocaleTimeString("ko-KR", { hour: "2-digit", minute: "2-digit" }) : "—";

export function ConnectionBanner() {
  const { state, lastReadyMs, failedAttempts, welcomeCount } = useConnection();
  if (state === "versionMismatch") {
    const native = "__TAURI_INTERNALS__" in window;
    return (
      <Banner
        tone="danger"
        actions={
          native ? (
            <Button size="sm" onClick={() => openSettings("diagnostics")}>
              WSL 설치 관리 열기
            </Button>
          ) : undefined
        }
      >
        {native
          ? "앱과 WSL 쪽 devbox의 버전이 다릅니다. 설정 → 앱 진단에서 WSL 쪽 devbox를 다시 설치하거나 앱을 다시 시작하세요."
          : "앱과 WSL 쪽 devbox의 버전이 다릅니다. WSL 쪽 devbox를 다시 설치하거나 두 버전을 맞춘 뒤 앱을 다시 시작하세요."}
      </Banner>
    );
  }
  if (state === "ready") return null;
  // Every valid Welcome increments welcomeCount, so a retry refusal never leaks across a Welcome
  // even when Welcome and the next disconnect happen within a single render batch.
  return (
    <Reconnecting key={welcomeCount} first={state === "connecting"} failed={failedAttempts} lastReadyMs={lastReadyMs} />
  );
}

/**
 * While the native gate is ready, the bridge accepts frames even if the daemon behind it hangs;
 * only the missing Welcome shows it. [다시 시도] is `gate_retry`, which forces a daemon restart.
 */
function Reconnecting({ first, failed, lastReadyMs }: { first: boolean; failed: number; lastReadyMs?: number }) {
  // The restart's own attempts count from the retry, so the offer returns only if they fail too.
  const [retriedAt, setRetriedAt] = useState(0);
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState(false);
  const running = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const updated = first ? "" : ` · 마지막 갱신 ${hhmm(lastReadyMs)}`;
  const counted = failed - retriedAt;
  if (!("__TAURI_INTERNALS__" in window) || counted < ATTEMPTS)
    return first ? null : <Banner tone="warn">WSL 쪽 devbox에 다시 연결하고 있습니다{updated}</Banner>;
  const retry = () => {
    if (running.current) return;
    running.current = true;
    setPending(true);
    setRefused(false);
    void invoke("gate_retry", { distro: null })
      .then(
        () => {
          if (mounted.current) setRetriedAt(failed);
        },
        () => {
          if (mounted.current) setRefused(true);
        },
      )
      .finally(() => {
        running.current = false;
        if (mounted.current) setPending(false);
      });
  };
  return (
    <Banner
      tone="warn"
      actions={
        <Button variant="primary" disabled={pending} onClick={retry}>
          다시 시도
        </Button>
      }
    >
      WSL 쪽 devbox가 응답하지 않습니다. [다시 시도]를 누르면 WSL 쪽 devbox를 다시 시작합니다.{updated}
      {refused && <span style={{ display: "block" }}>다시 시도하지 못했습니다. 잠시 후 다시 시도하세요.</span>}
    </Banner>
  );
}

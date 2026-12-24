import { useEffect, useRef, useState } from "react";
import { Button } from "../../ui";
import { useKept } from "../../workbench/kept";
import {
  appPreferences,
  configureShortcuts,
  type NativePreferences,
  type ShortcutStatus,
  setAutostart,
  shortcutStatus,
} from "./nativePreferences";
import form from "./SettingsForm.module.css";

type Field = "palette" | "bottom" | "capture";
const FIELDS: Field[] = ["palette", "bottom", "capture"];

export function NativeAutostartSettings() {
  const [preferences, setPreferences] = useState<NativePreferences | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const pending = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: attempt explicitly reloads native state.
  useEffect(() => {
    let cancelled = false;
    setError(null);
    void appPreferences()
      .then((value) => {
        if (!cancelled) setPreferences(value);
      })
      .catch(() => {
        if (!cancelled) setError("자동 시작 설정을 확인하지 못했습니다.");
      });
    return () => {
      cancelled = true;
    };
  }, [attempt]);
  const change = async (enabled: boolean) => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError(null);
    try {
      setPreferences(await setAutostart(enabled));
    } catch {
      setError("자동 시작 설정을 바꾸지 못했습니다. 다시 시도하세요.");
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return (
    <div>
      {preferences && (
        <label>
          <input
            type="checkbox"
            checked={preferences.autostart}
            disabled={busy}
            onChange={(event) => void change(event.target.checked)}
          />{" "}
          Windows 시작 시 devbox 실행
        </label>
      )}
      {error && (
        <p role="alert" style={{ color: "var(--danger)" }}>
          {error}
          {!preferences && <Button onClick={() => setAttempt((value) => value + 1)}>다시 시도</Button>}
        </p>
      )}
    </div>
  );
}

export function NativeShortcutSettings() {
  const [saved, setSaved] = useState(false);
  // Kept too: a save that ends after the tab was left and seen again shows there.
  const [status, setStatus] = useKept<ShortcutStatus | null>("shortcuts.status", null);
  // Only what was typed; the rest shows what was read.
  const [draft, setDraft] = useKept<Partial<Record<Field, string>>>("shortcuts.draft", {});
  const palette = draft.palette ?? status?.palette ?? "";
  const capture = draft.capture ?? status?.capture ?? "";
  const bottom = draft.bottom ?? status?.bottomTerminal ?? "";
  const type = (field: Field, value: string) => setDraft((now) => ({ ...now, [field]: value }));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const pending = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: attempt explicitly reloads native state.
  useEffect(() => {
    let cancelled = false;
    setError(null);
    void shortcutStatus()
      .then((value) => {
        if (!cancelled) setStatus(value);
      })
      .catch(() => {
        if (!cancelled) setError("전역 단축키 상태를 확인하지 못했습니다.");
      });
    return () => {
      cancelled = true;
    };
  }, [attempt]);
  const save = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setSaved(false);
    setError(null);
    const sent = draft;
    try {
      const value = await configureShortcuts(palette.trim(), bottom.trim() || null, capture.trim());
      setStatus(value);
      if (!value.paletteError && !value.bottomTerminalError && !value.captureError) {
        // What was typed since the save began stays.
        setDraft((now) => (FIELDS.every((field) => now[field] === sent[field]) ? {} : now));
        setSaved(true);
      }
    } catch {
      setError("단축키를 저장하지 못했습니다. Ctrl·Alt·Shift 조합과 다른 프로그램의 사용 여부를 확인하세요.");
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return (
    <section className={form.controls} aria-label="전역 단축키" onChangeCapture={() => setSaved(false)}>
      <h3>전역 단축키</h3>
      {status && (
        <>
          <p>
            <label>
              명령 팔레트 전역 단축키{" "}
              <input value={palette} disabled={busy} onChange={(event) => type("palette", event.target.value)} />
            </label>
          </p>
          {status.paletteError && (
            <p role="alert" style={{ color: "var(--danger)" }}>
              명령 팔레트: {status.paletteError}
            </p>
          )}
          <p>
            <label>
              하단 터미널 전역 단축키{" "}
              <input
                value={bottom}
                disabled={busy}
                placeholder="사용 안 함"
                onChange={(event) => type("bottom", event.target.value)}
              />
            </label>
          </p>
          {status.bottomTerminalError && (
            <p role="alert" style={{ color: "var(--danger)" }}>
              하단 터미널: {status.bottomTerminalError}
            </p>
          )}
          <p>
            <label>
              빠른 캡처 전역 단축키{" "}
              <input value={capture} disabled={busy} onChange={(event) => type("capture", event.target.value)} />
            </label>
          </p>
          {status.captureError && (
            <p role="alert" style={{ color: "var(--danger)" }}>
              빠른 캡처: {status.captureError}
            </p>
          )}
          <p>Ctrl·Alt·Shift 중 하나를 포함하세요. 하단 터미널은 비워 두면 사용하지 않습니다.</p>
          <Button disabled={busy} onClick={() => void save()}>
            전역 단축키 저장
          </Button>
          {saved && <p role="status">전역 단축키를 적용했습니다.</p>}
        </>
      )}
      {error && (
        <p role="alert" style={{ color: "var(--danger)" }}>
          {error}
          {!status && <Button onClick={() => setAttempt((value) => value + 1)}>다시 시도</Button>}
        </p>
      )}
    </section>
  );
}

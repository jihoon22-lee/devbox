import { useContext, useEffect, useState } from "react";
import { SECTIONS } from "../../shell/sections";
import { ActivityConsent } from "../activity/Consent";
import { setWorkspaceEnabled, useWorkspace, WorkspaceOwner } from "../projects/workspace";
import { NativeAutostartSettings } from "./NativeSettings";
import { isNative } from "./nativePreferences";
import {
  type StartSection,
  setStartSection,
  setTerminalFont,
  setTheme,
  setUiScale,
  type Theme,
  usePreferences,
} from "./preferences";
import form from "./SettingsForm.module.css";

function NumberPreference({
  label,
  value,
  min,
  max,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  onCommit(value: number): void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    const parsed = draft.trim() ? Number(draft) : Number.NaN;
    if (!Number.isFinite(parsed)) {
      setDraft(String(value));
      return;
    }
    const next = Math.min(max, Math.max(min, parsed));
    setDraft(String(next));
    onCommit(next);
  };
  return (
    <p>
      <label>
        {label}{" "}
        <input
          type="number"
          min={min}
          max={max}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") event.currentTarget.blur();
          }}
        />
      </label>
    </p>
  );
}

export function GeneralSettings() {
  const preferences = usePreferences();
  const owner = useContext(WorkspaceOwner);
  return (
    <section className={form.controls} aria-label="일반 설정">
      <h3>일반</h3>
      {isNative() && <NativeAutostartSettings />}
      {isNative() && <ActivityConsent />}
      <p>
        <label>
          테마{" "}
          <select value={preferences.theme} onChange={(event) => setTheme(event.target.value as Theme)}>
            <option value="system">시스템</option>
            <option value="dark">다크</option>
            <option value="light">라이트</option>
          </select>
        </label>
      </p>
      <p>배율과 글꼴 크기는 Enter를 누르거나 입력을 마치면 적용됩니다.</p>
      <NumberPreference
        label="UI 배율 (%)"
        min={90}
        max={150}
        value={Math.round(preferences.uiScale * 100)}
        onCommit={(value) => setUiScale(value / 100)}
      />
      <NumberPreference
        label="터미널 글꼴 크기"
        min={9}
        max={28}
        value={preferences.terminalFont}
        onCommit={setTerminalFont}
      />
      <p>
        <label>
          다음 시작 시 열 섹션{" "}
          <select
            value={preferences.startSection}
            onChange={(event) => setStartSection(event.target.value as StartSection)}
          >
            <option value="last">마지막으로 연 섹션</option>
            {SECTIONS.map((section) => (
              <option key={section.path} value={section.path}>
                {section.label}
              </option>
            ))}
          </select>
        </label>
      </p>
      {owner ? <WorkspaceSettings /> : <p>프로젝트별 작업 환경 기억은 주 창의 설정 → 일반에서 변경할 수 있습니다.</p>}
    </section>
  );
}

function WorkspaceSettings() {
  const workspace = useWorkspace();
  return (
    <>
      <label>
        <input type="checkbox" checked={workspace.enabled} onChange={(e) => setWorkspaceEnabled(e.target.checked)} />
        프로젝트별 작업 환경 기억
      </label>
      <p>
        패널 배치, 파일 경로와 탭·분할·커서·스크롤 위치, 선택한 실행 ID를 이 기기에 저장합니다. 복원할 때 명령을 다시
        실행하지 않습니다. 끄면 이 복원 정보만 지우고 초안과 터미널 세션은 유지합니다.
      </p>
      {workspace.unavailable && (
        <p role="alert">작업 환경 설정을 저장하거나 불러오지 못했습니다. 브라우저 저장 공간과 권한을 확인하세요.</p>
      )}
    </>
  );
}

import { useQuery } from "@tanstack/react-query";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isNative } from "./nativePreferences";

const names = {
  supervise: "WSL 준비 시작",
  distro: "배포판 확인",
  systemd: "systemd 확인",
  "user-manager": "사용자 서비스 관리자 확인",
  "bundle-read": "내장 데몬 정보 준비",
  "bundle-hash": "설치용 해시 준비",
  "install-kept": "설치본 유지",
  "install-sent": "데몬 설치",
  setup: "환경 설정",
  doctor: "환경 점검",
  bridge: "브리지 연결",
};

interface StartupTimings {
  attempts: number;
  phases: Partial<Record<keyof typeof names, number>>;
  firstData: { elapsedMs: number; visible: boolean } | null;
}

const valid = (ms: number) => Number.isSafeInteger(ms) && ms >= 0;
async function readStartup() {
  const { attempts, phases, firstData } = await invoke<StartupTimings>("startup_timings");
  if (
    !valid(attempts) ||
    !phases ||
    (firstData && (!valid(firstData.elapsedMs) || typeof firstData.visible !== "boolean"))
  )
    throw Error("Invalid startup timings");
  const rows = (Object.keys(names) as (keyof typeof names)[]).flatMap((key) => {
    const ms = phases[key];
    return ms !== undefined && valid(ms) ? [{ label: names[key], ms }] : [];
  });
  if (firstData)
    rows.push({
      label: firstData.visible ? "에이전트 목록 첫 표시" : "에이전트 목록 첫 그리기 (숨김·최소화 또는 상태 미확인)",
      ms: firstData.elapsedMs,
    });
  return { attempts, rows };
}

export function useStartupTimings(visible: boolean) {
  const main = isNative() && getCurrentWindow().label === "main";
  const timings = useQuery({
    queryKey: ["startup_timings"],
    queryFn: readStartup,
    enabled: main && visible,
    retry: false,
    staleTime: 0,
    networkMode: "always",
    refetchOnWindowFocus: false,
  });
  return { main, timings };
}

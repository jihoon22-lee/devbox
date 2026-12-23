import { Button } from "../../ui";
import s from "./RunsPage.module.css";
import { useSystemView } from "./systemView";
export type ObservationView = "system" | "ports" | "processes" | "units";
export const observationLabels = {
  system: "WSL 리소스",
  ports: "포트 목록",
  processes: "프로세스 목록",
  units: "사용자 서비스",
};
export function ObservationNavigation() {
  const { view, set } = useSystemView();
  return (
    <nav className={s.navigation} aria-label="시스템 상태">
      {(["ports", "processes", "units", "system"] as const).map((target) => (
        <Button key={target} aria-current={target === view ? "page" : undefined} onClick={() => set(target)}>
          {observationLabels[target]}
        </Button>
      ))}
    </nav>
  );
}

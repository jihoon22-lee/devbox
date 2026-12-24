import { useRouter, useRouterState } from "@tanstack/react-router";
import { Settings } from "lucide-react";
import { useAgentSummary } from "../features/agents/AgentData";
import { openSettings } from "../features/settings/open";
import { Badge, IconButton } from "../ui";
import { goSection } from "../workbench/history";
import { activePane } from "../workbench/layout";
import { useWorkbench } from "../workbench/store";
import styles from "./Frame.module.css";
import { SECTIONS } from "./sections";

export function ActivityBar() {
  const router = useRouter();
  const agents = useAgentSummary();
  const path = useRouterState({ select: (s) => s.location.pathname });
  const settings = useWorkbench(({ layout }) => {
    const target = activePane(layout);
    return target?.kind === "page" && target.name === "settings";
  });
  return (
    <nav aria-label="섹션" className={styles.sectionNav}>
      {SECTIONS.map((s) => (
        <div key={s.path} style={{ position: "relative" }}>
          <IconButton
            label={s.label}
            icon={s.icon}
            shortcut={["Ctrl", String(s.digit)]}
            pressed={path.startsWith(s.path)}
            onClick={() => goSection(s.path, router)}
          />
          {s.path === "/agents" && !!agents?.attention && (
            <Badge
              aria-label={`주의가 필요한 에이전트 작업 ${agents.attention}개`}
              tone={agents.failed ? "danger" : "warn"}
              style={{ position: "absolute", right: -4, top: -2, pointerEvents: "none" }}
            >
              {agents.attention}
            </Badge>
          )}
        </div>
      ))}
      <span style={{ flex: 1 }} />
      <IconButton label="설정" icon={<Settings size={20} />} pressed={settings} onClick={() => openSettings()} />
    </nav>
  );
}

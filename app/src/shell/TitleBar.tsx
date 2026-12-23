import { Search } from "lucide-react";
import type { ReactNode } from "react";
import { NotificationCenter } from "../features/notifications/NotificationCenter";
import { NewTerminalControls } from "../features/terminal/NewTerminalControls";
import { Button, Kbd } from "../ui";
import s from "./Frame.module.css";

export function TitleBar({ project, onOpenPalette }: { project: ReactNode; onOpenPalette: () => void }) {
  return (
    <header className={s.titleBar}>
      <strong style={{ fontSize: "var(--text-sm)" }}>devbox</strong>
      {project}
      <NewTerminalControls />
      <span style={{ flex: 1 }} />
      <NotificationCenter />
      <Button variant="ghost" size="sm" onClick={onOpenPalette} aria-label="명령 팔레트 열기">
        <Search size={14} /> 명령·검색 <Kbd keys={["Ctrl", "Shift", "P"]} />
      </Button>
    </header>
  );
}

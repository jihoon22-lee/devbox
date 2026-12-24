import { useState } from "react";
import type { ToolResult } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { Button, StatusDot } from "../../../ui";
import { useFavouriteTools } from "./favourites";
import { InstallResult } from "./InstallResult";
import { ToolDetail, useChatCheck } from "./ToolDetail";
import { knownTool, runningPath, type ToolCard, toolName, UNKNOWN_TEXT } from "./toolChecks";
import { useInstall, WINDOWS_STARTED } from "./useInstall";

const RESULT: Record<ToolResult, { tone: "ok" | "warn" | "danger" | "idle"; text: string }> = {
  ok: { tone: "ok", text: "정상" },
  old: { tone: "warn", text: "업데이트 필요" },
  missing: { tone: "danger", text: "설치되어 있지 않음" },
  unknown: { tone: "idle", text: "확인하지 못함" },
  problem: { tone: "danger", text: "문제 있음" },
};

/** One tool's card: what was found, what to do next, and the rest when it is opened. */
export function ToolRow({
  card,
  profile,
  busy,
  onRecheck,
}: {
  card: ToolCard;
  profile: { id: string; label: string } | undefined;
  busy: "checking" | "reading" | null;
  onRecheck: () => void;
}) {
  const [row] = card.rows;
  const tool = row!.tool!;
  const key = toolName(card);
  const [open, setOpen] = useState(false);
  const [guide, setGuide] = useState("");
  const favourite = useFavouriteTools((state) => state.ids.includes(card.id));
  const toggle = useFavouriteTools((state) => state.toggle);
  const install = useInstall();
  const chat = useChatCheck(profile?.id, tool);
  // An installed tool that only misbehaves is not installed again; tmux is updated by its package.
  const installable =
    tool.result === "missing" || tool.result === "old" || (tool.result === "problem" && key === "tmux");
  const plan = useRpcQuery("tools.install_command", { id: card.id }, { enabled: installable }).data;
  const name = knownTool(key) ? card.name : (profile?.label ?? card.name);
  const path = runningPath(tool);
  const { tone, text } = RESULT[tool.result];
  const disabled = busy !== null;
  const started = install.sessionId !== null || install.notice === WINDOWS_STARTED;
  return (
    <article aria-label={name} style={{ marginBottom: "var(--space-4)" }}>
      <div style={{ display: "flex", gap: "var(--space-2)", flexWrap: "wrap", alignItems: "center" }}>
        <Button variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          {name}
        </Button>
        <StatusDot tone={tone} label={text} />
        <span>{text}</span>
        {tool.version && <span>{tool.version}</span>}
        {path && <code>{path}</code>}
        <Button size="sm" variant="ghost" aria-pressed={favourite} onClick={() => toggle(card.id)}>
          즐겨찾기
        </Button>
      </div>
      {busy && <p role="status">{busy === "reading" ? "셸 환경을 읽는 중…" : "점검 중…"}</p>}
      {tool.result === "old" && <p>{tool.needs} 이상이 필요합니다.</p>}
      {tool.result === "unknown" && tool.reason && <p>{UNKNOWN_TEXT[tool.reason]}</p>}
      {tool.result === "problem" && (
        <p>
          <span>{row!.message}</span> {row!.fix && <code>{row!.fix}</code>}
        </p>
      )}
      <Button size="sm" disabled={disabled} onClick={onRecheck}>
        다시 점검
      </Button>{" "}
      {installable && (plan?.kind === "wsl" || plan?.kind === "windows") && (
        <Button
          size="sm"
          disabled={disabled || install.busy}
          aria-label={plan.kind === "wsl" ? plan.title : "Docker Desktop 설치"}
          onClick={() => install.ask({ ...plan })}
        >
          설치
        </Button>
      )}
      {installable && plan?.kind === "manual" && (
        <Button size="sm" disabled={disabled} onClick={() => setGuide(plan.text)}>
          설치 안내
        </Button>
      )}
      {installable && guide && <p role="status">{guide}</p>}
      <InstallResult install={install} />
      {started && tool.result !== "ok" && <p>설치가 끝나면 [다시 점검]을 누르세요.</p>}
      {install.dialog}
      {open && (
        <ToolDetail
          tool={tool}
          name={name}
          agent={card.group === "agent"}
          profile={profile?.id}
          chat={chat}
          disabled={disabled}
        />
      )}
    </article>
  );
}

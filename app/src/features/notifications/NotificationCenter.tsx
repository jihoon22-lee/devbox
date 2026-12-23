import * as D from "@radix-ui/react-dialog";
import { useNavigate } from "@tanstack/react-router";
import { Bell, X } from "lucide-react";
import { useRef, useState } from "react";
import { useVisibleClock } from "../../shell/visibility";
import { Button } from "../../ui/Button";
import { applyLink, readLink } from "../../workbench/links";
import { useAgentSummary } from "../agents/AgentData";
import { failureLabel } from "../agents/model";
import { runNavigationState } from "../runs/search";
import s from "./NotificationCenter.module.css";
import { safeTarget, useNotifications } from "./store";
export function relativeTime(atMs: number, now: number) {
  const minutes = Math.floor(Math.max(0, now - atMs) / 60_000);
  return minutes === 0
    ? "방금"
    : minutes < 60
      ? `${minutes}분 전`
      : minutes < 1440
        ? `${Math.floor(minutes / 60)}시간 전`
        : `${Math.floor(minutes / 1440)}일 전`;
}
export function NotificationCenter() {
  const [open, setOpen] = useState(false);
  const { items, unread, idleSnoozeUntilMs, markRead, markAllRead, clear, snoozeIdle, clearIdleSnooze } =
    useNotifications();
  const navigate = useNavigate();
  // The pane an item opened keeps the focus: the closing center must not hand it back to the bell.
  const opened = useRef(false);
  const now = useVisibleClock(open ? 60_000 : false);
  const effectiveNow = Math.max(now, Date.now());
  const snoozed = idleSnoozeUntilMs > effectiveNow;
  const snoozeMinutes = Math.max(1, Math.ceil((idleSnoozeUntilMs - effectiveNow) / 60_000));
  const tasks = useAgentSummary()?.tasks;
  const missing = new Set(tasks?.filter((t) => t.reason === "claude_conversation_missing").map((t) => t.id));
  return (
    <D.Root open={open} onOpenChange={setOpen} modal={false}>
      <D.Trigger asChild>
        <Button variant="ghost" size="sm" aria-label={`알림 ${unread}개`}>
          <Bell size={16} aria-hidden="true" />
          {unread > 0 && <span>{unread}</span>}
        </Button>
      </D.Trigger>
      <D.Portal>
        <D.Content
          className={s.center}
          aria-describedby={undefined}
          onCloseAutoFocus={(event) => {
            if (opened.current) event.preventDefault();
            opened.current = false;
          }}
        >
          <div className={s.header}>
            <D.Title>알림 센터 · 읽지 않음 {unread}개</D.Title>
            <D.Close asChild>
              <Button size="sm" variant="ghost" aria-label="알림 센터 닫기">
                <X size={14} />
              </Button>
            </D.Close>
          </div>
          <div className={s.actions}>
            <Button size="sm" onClick={markAllRead}>
              모두 읽음
            </Button>
            <Button size="sm" onClick={clear}>
              비우기
            </Button>
            {snoozed ? (
              <Button size="sm" onClick={clearIdleSnooze}>
                다음 지시 대기 알림 다시 켜기 ({snoozeMinutes}분 남음)
              </Button>
            ) : (
              <Button size="sm" onClick={() => snoozeIdle(30 * 60_000)}>
                다음 지시 대기 알림 30분 끄기
              </Button>
            )}
          </div>
          <div className={s.items}>
            {!items.length && <p>알림이 없습니다</p>}
            {items.map((item) => (
              <button
                key={item.key}
                type="button"
                className={s.item}
                data-read={item.read}
                onClick={() => {
                  markRead(item.key);
                  setOpen(false);
                  const target = safeTarget(item.target);
                  if (!target) return;
                  const link = readLink(target.to, target.search ?? {});
                  if (link) {
                    // Refused by a limit, or no pane at all: the bell takes the focus back as usual.
                    opened.current = applyLink(link) && !!link.target;
                  } else
                    void navigate({
                      to: target.to,
                      ...(target.to === "/runs" ? { state: runNavigationState() } : {}),
                      search: (previous: Record<string, unknown>) => ({
                        ...(typeof previous.gateway === "string" ? { gateway: previous.gateway } : {}),
                        ...(previous.renderer === "dom" ? { renderer: "dom" } : {}),
                        ...target.search,
                      }),
                    });
                }}
              >
                <strong>
                  {!item.read && <span role="img" aria-label="읽지 않음" className={s.dot} />}
                  {item.title}
                </strong>
                {item.body && <span>{item.body}</span>}
                {item.kind === "agent" && item.id && missing.has(item.id) && /(?:^| — )exit:1$/.test(item.body) && (
                  <span>현재 작업 · {failureLabel("claude_conversation_missing")}</span>
                )}
                <time dateTime={new Date(item.atMs).toISOString()}>{relativeTime(item.atMs, now)}</time>
              </button>
            ))}
          </div>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

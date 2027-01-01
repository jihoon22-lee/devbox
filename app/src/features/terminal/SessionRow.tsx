import { MoreHorizontal } from "lucide-react";
import { useState } from "react";
import { Button, IconButton, Menu, type MenuItem, StatusDot } from "../../ui";
import { ResourcePanel } from "../runs/TaskResources";
import s from "./TerminalPage.module.css";
import type { Session } from "./useSessions";

export interface SessionRowProps {
  session: Session;
  /** Omitted when the list already says which project it shows. */
  projectName?: string;
  folder: { short: string; full: string };
  bell: boolean;
  /** The typed name while this row is being renamed. */
  draft?: string;
  renaming: boolean;
  closing: boolean;
  /** The shell of the active pane. */
  current: boolean;
  openItems: MenuItem[];
  onOpen: () => void;
  onDraft: (title: string | undefined) => void;
  onSave: () => void;
  onPopout: () => void;
  onChangeProject: () => void;
  onViewFolder: () => void;
  onEnd: () => void;
}

export function SessionRow({
  session,
  projectName,
  folder,
  bell,
  draft,
  renaming,
  closing,
  current,
  openItems,
  onOpen,
  onDraft,
  onSave,
  onPopout,
  onChangeProject,
  onViewFolder,
  onEnd,
}: SessionRowProps) {
  const [resources, showResources] = useState(false);
  const program = [projectName, session.command].filter(Boolean).join(" · ");
  // Agent terminals follow their task, and a start configuration's shells keep its project.
  const linkItems: MenuItem[] =
    session.kind === "agent"
      ? []
      : session.origin === "launch"
        ? [{ label: "시작 구성이 연 터미널(연결 고정)", disabled: true, onSelect: () => {} }]
        : [{ label: "프로젝트 연결 바꾸기…", afterClose: true, onSelect: onChangeProject }];
  return (
    <div className={s.row} data-terminal-list-session={session.id}>
      {draft !== undefined ? (
        <form
          className={s.rename}
          onSubmit={(event) => {
            event.preventDefault();
            onSave();
          }}
        >
          <input
            aria-label={`${session.title} 이름`}
            value={draft}
            disabled={renaming}
            autoFocus
            onChange={(event) => onDraft(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") onDraft(undefined);
            }}
          />
          <Button size="sm" disabled={!draft.trim() || renaming} type="submit">
            저장
          </Button>
          <Button size="sm" onClick={() => onDraft(undefined)}>
            취소
          </Button>
        </form>
      ) : (
        <button
          type="button"
          className={s.session}
          disabled={!session.alive}
          aria-current={current ? "true" : undefined}
          onClick={onOpen}
        >
          <StatusDot tone={session.alive ? "ok" : "idle"} label={session.alive ? "실행 중" : "종료됨"} />
          {bell && <StatusDot tone="warn" label="터미널 벨" />}
          <span className={s.text}>
            <span>{session.title}</span>
            <span className={s.command} title={folder.full}>
              <span className={s.program}>{folder.short ? `${program} · ` : program}</span>
              {folder.short && (
                // Cut at its start, where paths are alike; `bdi` keeps `~/`, `/` and dots in place.
                <span className={s.folder}>
                  <bdi dir="ltr">{folder.short}</bdi>
                </span>
              )}
            </span>
          </span>
        </button>
      )}
      {resources && (
        <ResourcePanel
          target={{ kind: "terminal", id: session.id }}
          label={session.title}
          close={() => showResources(false)}
        />
      )}
      <Menu
        trigger={<IconButton label={`${session.title} 메뉴`} onClick={() => {}} icon={<MoreHorizontal size={16} />} />}
        items={[
          {
            label: "이름 바꾸기",
            afterClose: true,
            disabled: renaming || closing,
            onSelect: () => onDraft(session.title),
          },
          ...linkItems,
          ...(session.alive ? [{ label: "이 폴더 보기", afterClose: true, onSelect: onViewFolder }] : []),
          ...(session.alive && session.kind === "shell"
            ? [{ label: "자원 상세", afterClose: true, onSelect: () => showResources(true) }]
            : []),
          ...openItems.map((item) => ({ ...item, disabled: item.disabled || !session.alive })),
          { label: "새 창으로", disabled: !session.alive, onSelect: onPopout },
          {
            label: session.kind === "agent" ? "에이전트 화면에서 종료" : "터미널 끝내기",
            afterClose: true,
            danger: true,
            disabled: closing || session.kind === "agent",
            onSelect: onEnd,
          },
        ]}
      />
    </div>
  );
}

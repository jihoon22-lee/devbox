import { useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import type { Methods } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { shortFolder } from "../../shell/homePath";
import { useStartSource } from "../../shell/startSource";
import { Banner, Button, ErrorState, Tabs } from "../../ui";
import { useKept } from "../../workbench/kept";
import { PaneContext, usePane } from "../../workbench/pane";
import { FolderChanges } from "./FolderChanges";
import { FolderFile } from "./FolderFile";
import s from "./Folders.module.css";
import { FolderTree } from "./FolderTree";
import { readsView, useFolderView } from "./useFolderView";
import { useRegisterFolder } from "./useRegisterFolder";

interface Props {
  target: Methods["folders.open"]["params"];
  /** Where the shell is now, to offer following it. */
  currentPath?: string;
  /** Shows that part alone, without its own tabs. */
  only?: "files" | "changes";
  canRegister?: boolean;
  /** What to say instead of the refusal when the folder is gone and cannot come back. */
  goneText?: string;
  /** The view is the pane itself: it stays while the tab is hidden, and new work starts in its folder. */
  inPane?: boolean;
  /** Offers [닫기] where the folder could not be opened. */
  onClose?: () => void;
}

/** A task's or a shell's folder, read-only. It knows nothing of the dialog or pane around it. */
export function FolderView(props: Props) {
  const pane = usePane();
  // A dialog opened from a pane keeps nothing: without the pane's ID `useKept` is ordinary state.
  const apart = useMemo(() => ({ ...pane, id: undefined }), [pane]);
  return (
    <PaneContext.Provider value={props.inPane ? pane : apart}>
      <Opened key={JSON.stringify(props.target)} {...props} />
    </PaneContext.Provider>
  );
}

function Opened({ target, currentPath, only, canRegister = true, goneText, inPane, onClose }: Props) {
  const { view, notice, error, lost, reopen } = useFolderView(target);
  const qc = useQueryClient();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const registration = useRegisterFolder();
  const [tab, setTab] = useKept("folder.tab", "files");
  const { active } = usePane();
  useStartSource("page", inPane && active && view ? { kind: "folder", path: view.path } : undefined);
  // The general text for a lost connection is about changes; opening a folder only reads.
  const message =
    error &&
    (error.code === "connection_lost"
      ? { title: "연결이 끊겨 폴더를 열지 못했습니다.", action: "연결되면 다시 여세요." }
      : messageFor(error.code, error.detail));
  const shownTab = only ?? (view?.git ? tab : "files");
  const refresh = (shown: Methods["folders.open"]["result"]) => {
    void qc.invalidateQueries({ predicate: (q) => readsView(q, shown.id) });
    // Only opening tells whether the folder has become a repository. A shell that is elsewhere would be followed.
    if (!shown.git && ("task" in target || currentPath === shown.path)) reopen();
  };
  return (
    <div className={s.view}>
      {view && (
        <header className={s.header}>
          <span className={s.path} title={view.path}>
            {shortFolder(view.path, home)}
          </span>
          <Button size="sm" onClick={() => refresh(view)}>
            새로고침
          </Button>
        </header>
      )}
      {notice && <Banner tone="info">{notice}</Banner>}
      {goneText && error?.code === "folders.gone" ? (
        <p className={s.note}>{goneText}</p>
      ) : (
        message && (
          <ErrorState
            title={message.title}
            diagnosticId={error.diagnosticId}
            action={
              <>
                {message.action && <span>{message.action}</span>}
                <Button onClick={reopen}>다시 열기</Button>
                {onClose && <Button onClick={onClose}>닫기</Button>}
              </>
            }
          />
        )
      )}
      {!view && !error && <p role="status">폴더를 여는 중…</p>}
      {view && (
        <>
          {currentPath !== undefined && currentPath !== view.path && (
            <Banner
              tone="warn"
              actions={
                <Button size="sm" onClick={reopen}>
                  현재 폴더로 바꾸기
                </Button>
              }
            >
              셸이 다른 폴더로 옮겼습니다.
            </Banner>
          )}
          {canRegister && registration.offered(view.path) && (
            <Banner
              tone="info"
              actions={
                <Button size="sm" disabled={registration.pending} onClick={() => void registration.register(view.path)}>
                  프로젝트로 등록
                </Button>
              }
            >
              보기만 할 수 있습니다. 고치려면 프로젝트로 등록하세요.
            </Banner>
          )}
          {!only && (
            <Tabs
              label="폴더 보기"
              active={shownTab}
              items={[{ id: "files", label: "파일" }, ...(view.git ? [{ id: "changes", label: "변경" }] : [])]}
              onSelect={setTab}
            />
          )}
          <Body key={view.path} view={view} tab={shownTab} lost={lost} />
        </>
      )}
    </div>
  );
}

function Body({
  view,
  tab,
  lost,
}: {
  view: Methods["folders.open"]["result"];
  tab: string;
  lost: ReturnType<typeof useFolderView>["lost"];
}) {
  // By path: another folder has other files.
  const [file, setFile] = useKept<string | undefined>(`folder.file:${view.path}`, undefined);
  const [change, setChange] = useKept<string | undefined>(`folder.change:${view.path}`, undefined);
  const [expanded, setExpanded] = useKept<ReadonlySet<string>>(`folder.expanded:${view.path}`, () => new Set<string>());
  const toggle = (dir: string) =>
    setExpanded((open) => {
      const next = new Set(open);
      if (!next.delete(dir)) next.add(dir);
      return next;
    });
  if (tab === "changes")
    return view.git ? (
      <FolderChanges view={view.id} selected={change} onSelect={setChange} lost={lost} />
    ) : (
      <p className={s.note}>Git 저장소가 아니라 변경을 볼 수 없습니다.</p>
    );
  return (
    <div className={s.split}>
      <div className={s.side}>
        <FolderTree
          view={view.id}
          selected={file}
          onSelect={setFile}
          expanded={expanded}
          onToggle={toggle}
          lost={lost}
        />
      </div>
      <div className={s.content}>{file && <FolderFile key={file} view={view.id} path={file} lost={lost} />}</div>
    </div>
  );
}

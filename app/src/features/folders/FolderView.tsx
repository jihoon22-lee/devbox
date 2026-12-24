import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Methods } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { useRpcQuery } from "../../rpc/query";
import { shortFolder } from "../../shell/homePath";
import { Banner, Button, ErrorState, Tabs } from "../../ui";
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
}

/** A task's or a shell's folder, read-only. It knows nothing of the dialog or pane around it. */
export function FolderView(props: Props) {
  return <Opened key={JSON.stringify(props.target)} {...props} />;
}

function Opened({ target, currentPath, only, canRegister = true, goneText }: Props) {
  const { view, notice, error, lost, reopen } = useFolderView(target);
  const qc = useQueryClient();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const registration = useRegisterFolder();
  const [tab, setTab] = useState("files");
  // The general text for a lost connection is about changes; opening a folder only reads.
  const message =
    error &&
    (error.code === "connection_lost"
      ? { title: "연결이 끊겨 폴더를 열지 못했습니다.", action: "연결되면 다시 여세요." }
      : messageFor(error.code, error.detail));
  const shownTab = only ?? (view?.git ? tab : "files");
  return (
    <div className={s.view}>
      {view && (
        <header className={s.header}>
          <span className={s.path} title={view.path}>
            {shortFolder(view.path, home)}
          </span>
          <Button size="sm" onClick={() => void qc.invalidateQueries({ predicate: (q) => readsView(q, view.id) })}>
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
          {/* Another folder has other files: what was picked does not carry over. */}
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
  const [file, setFile] = useState<string>();
  const [change, setChange] = useState<string>();
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set<string>());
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

import { useId, useRef, useState } from "react";
import { useRpcQuery } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";
import { useSessions } from "../terminal/useSessions";
import s from "./FolderDialog.module.css";

export function FolderDialog(props: {
  title: string;
  confirmLabel: string;
  initial: string;
  problem?: string;
  /** A returned text is shown in the dialog as an error. */
  onSubmit: (path: string) => Promise<string | undefined>;
  onClose: () => void;
}) {
  const form = useId();
  const [path, setPath] = useState(props.initial);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState(false);
  // What was submitted takes the focus itself; only a cancelled dialog gives it back.
  const submitted = useRef(false);
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const sessions = useSessions();
  const shared = useOptionalProjectData();
  const own = useProjectList(!shared);
  const groups = [
    { label: "홈", paths: home ? [home] : [] },
    {
      label: "열린 터미널의 폴더",
      paths: sessions.items.filter((item) => item.alive).map((item) => item.currentPath ?? item.cwd),
    },
    { label: "프로젝트 폴더", paths: (shared ?? own).data?.items.map((project) => project.path) ?? [] },
  ];
  const submit = async () => {
    if (pending || !path) return;
    setError(undefined);
    setPending(true);
    submitted.current = true;
    const failed = await props.onSubmit(path);
    setPending(false);
    setError(failed);
  };
  const cancel = () => {
    if (pending) return;
    submitted.current = false;
    props.onClose();
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && cancel()}
      onCloseAutoFocus={(event) => {
        if (submitted.current) event.preventDefault();
      }}
      title={props.title}
      description={props.problem}
      footer={
        <>
          <Button disabled={pending} onClick={cancel}>
            취소
          </Button>
          <Button variant="primary" type="submit" form={form} disabled={pending || !path}>
            {props.confirmLabel}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className={s.form}
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <label>
          폴더
          <input value={path} spellCheck={false} onChange={(event) => setPath(event.target.value)} />
        </label>
      </form>
      {error && (
        <p role="alert" className={s.error}>
          {error}
        </p>
      )}
      {groups.map(
        (group) =>
          group.paths.length > 0 && (
            <fieldset key={group.label} className={s.group}>
              <legend>{group.label}</legend>
              {[...new Set(group.paths)].map((folder) => (
                <Button key={folder} variant="ghost" size="sm" disabled={pending} onClick={() => setPath(folder)}>
                  {folder}
                </Button>
              ))}
            </fieldset>
          ),
      )}
    </Dialog>
  );
}

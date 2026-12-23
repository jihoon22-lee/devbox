import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";
import s from "./TerminalPage.module.css";
import type { Session } from "./useSessions";

export function SessionProjectDialog({ session, onClose }: { session: Session; onClose: () => void }) {
  const change = useRpcMutation("terminal.set_project");
  const cache = useQueryClient();
  const shared = useOptionalProjectData();
  const own = useProjectList(!shared);
  const projects = shared ?? own;
  // The link the user is looking at. The list refetches on its own, so it is not read from `session` again.
  const [current, setCurrent] = useState(session.projectId);
  const [next, setNext] = useState<string | null>();
  const [error, setError] = useState<string>();
  const unknownOrigin = !session.origin;
  const listed = projects.data?.items.find((project) => project.id === current)?.name;
  // Only a list that has answered can say a project is unknown.
  const currentName = !current
    ? "미연결"
    : (listed ?? (projects.data || projects.isError ? "프로젝트 확인 불가" : undefined));
  const targets = [{ id: null, name: "미연결" }, ...(projects.data?.items ?? [])];
  const save = async () => {
    if (next === undefined) return;
    setError(undefined);
    try {
      await change.mutateAsync({
        id: session.id,
        projectId: next,
        expect: { projectId: current },
        confirmed: unknownOrigin,
      });
    } catch (failure) {
      const refused = failure instanceof RpcError ? failure : new RpcError("internal");
      if (refused.code === "terminal.state_changed") {
        setCurrent((refused.detail as { project_id: string | null }).project_id);
        setNext(undefined);
      }
      setError(messageText(refused.code, refused.detail, refused.diagnosticId));
      return;
    }
    onClose();
    await cache.invalidateQueries({ queryKey: ["terminal.list"] });
  };
  return (
    <Dialog
      open
      title="프로젝트 연결 바꾸기"
      description="실행 중인 명령과 폴더는 그대로입니다."
      onOpenChange={(open) => {
        if (!open && !change.isPending) onClose();
      }}
      footer={
        <>
          <Button disabled={change.isPending} onClick={onClose}>
            취소
          </Button>
          <Button
            variant="primary"
            disabled={next === undefined || next === current || change.isPending}
            onClick={() => void save()}
          >
            {unknownOrigin ? "확인하고 바꾸기" : "프로젝트 연결 바꾸기"}
          </Button>
        </>
      }
    >
      <dl className={s.facts}>
        <dt>터미널</dt>
        <dd>{session.title}</dd>
        <dt>폴더</dt>
        <dd>{session.currentPath ?? session.cwd}</dd>
        <dt>지금 연결</dt>
        <dd>{currentName}</dd>
      </dl>
      {unknownOrigin && <p>연 방법을 알 수 없는 터미널입니다. 이 터미널과 새 연결이 맞는지 확인해 주세요.</p>}
      <fieldset className={s.targets} disabled={change.isPending}>
        <legend>새 연결</legend>
        {targets.map((target) => (
          <label key={target.id ?? ""}>
            <input
              type="radio"
              name="session-project"
              checked={next === target.id}
              disabled={target.id === current}
              onChange={() => setNext(target.id)}
            />
            {target.name}
          </label>
        ))}
      </fieldset>
      {projects.isError && <p role="alert">프로젝트 목록을 불러오지 못했습니다.</p>}
      {!projects.data && !projects.isError && <p role="status">프로젝트 목록을 불러오고 있습니다</p>}
      {error && <p role="alert">{error}</p>}
    </Dialog>
  );
}

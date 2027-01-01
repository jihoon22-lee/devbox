import { useEffect, useState } from "react";
import { useStore } from "zustand";
import { useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useCommands } from "../../../shell/commands";
import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { useProjectList } from "../../projects/ProjectData";
import { useCurrentProject } from "../../projects/store";
import { shown } from "../chat/unseen";
import { useAgentsUi } from "../ui";
import { AddDefinition } from "./AddDefinition";
import s from "./Context.module.css";
import { SaveSelection, Selection, useLibrary } from "./Library";
import { type ContextRequest, draftFrom } from "./model";
import { type Opening, shelf, showContext } from "./shelf";
import { goToTask, useAppend } from "./useAppend";

export function ContextHost() {
  const { client } = useRpcSession();
  const store = shelf(client);
  const open = useStore(store, (s) => s.open);
  useEffect(
    () =>
      useCommands.getState().register({
        id: "agents.materials",
        label: "참고 자료 · 선택과 작업 구성",
        run: () => {
          if (!composing()) showContext(client, { projectId: useCurrentProject.getState().id ?? undefined });
        },
      }),
    [client],
  );
  return open && <ContextDialog opening={open} close={() => store.setState({ open: undefined })} />;
}

function ContextDialog({ opening, close }: { opening: Opening; close: () => void }) {
  const lib = useLibrary(opening.selected);
  const [projectId, pickProject] = useState(opening.projectId ?? "");
  const projects = useProjectList();
  const tasks = useRpcQuery("agents.list", { includeClosedHours: 24 });
  const profiles = useRpcQuery("agents.profiles", {});
  const links = useRpcQuery(
    "agents.task_links",
    { id: opening.task ?? "" },
    { enabled: !!opening.task, refetchOnMount: "always" },
  );
  useTopicInvalidation(
    "agents.changed",
    [["agents.task_links", { id: opening.task ?? "" }]],
    (event) => event.id === opening.task,
  );
  const [taskId, choose] = useState(opening.task ?? "");
  const [profile, pick] = useState("");
  const owner = tasks.data?.items.find((item) => item.id === opening.task);
  const active = tasks.data?.items.filter((t) => t.state !== "closed") ?? [];
  const chosen = active.find((t) => t.id === taskId);
  const parent = links.data?.origin?.origin;
  const append = useAppend(lib.sources, close);
  const target = projectId || null;
  const removed =
    !!target && (!projects.data?.items.some((p) => p.id === target) || !!projects.error || projects.isFetching);
  const options =
    profiles.data?.items.filter(
      (item) => item.id !== owner?.profile && !profiles.data?.handoverBlocked?.includes(item.id),
    ) ?? [];
  const enabled = lib.available && !removed && !append.busy;
  const launch = async (kind: ContextRequest["kind"]) => {
    if (!enabled || composing() || useAgentsUi.getState().creating) return;
    const origin = kind === "new" ? undefined : opening.task;
    if (kind !== "new" && (!origin || !lib.sources.length)) return;
    if (
      kind === "handover" &&
      (!options.some((p) => p.id === profile) || !owner || profiles.isFetching || profiles.isError)
    )
      return;
    if (!(await lib.checked()) || useAgentsUi.getState().creating) return;
    const draft = draftFrom({
      kind,
      origin,
      projectId: target,
      sources: lib.sources,
      recipe: lib.recipe,
      profile: kind === "handover" ? profile : undefined,
    });
    close();
    useAgentsUi.getState().setCreating(true, draft, null);
  };
  const visit = (id: string) => {
    close();
    goToTask(id);
  };
  return (
    <>
      <Dialog
        open
        title="참고 자료"
        width={720}
        onOpenChange={(open) => {
          if (!open && !append.busy) close();
        }}
        footer={
          <Button disabled={append.busy} onClick={close}>
            닫기
          </Button>
        }
      >
        <div className={s.stack}>
          <p className={s.hint}>
            체크한 내용만 전달합니다. 주 창을 트레이로 숨겨도 담은 자료는 남습니다. 지우려면 [빼기]를 누르고, 다음에도
            쓰려면 묶음으로 저장하세요. 앱을 종료하거나 분리 창을 닫으면 그 창의 임시 자료가 사라집니다.
          </p>
          <Selection lib={lib} />
          <div className={s.group}>
            <label>
              묶음을 저장하거나 새 작업을 만들 프로젝트
              <select disabled={lib.checking} value={projectId} onChange={(e) => pickProject(e.target.value)}>
                <option value="">프로젝트 미연결</option>
                {projects.data?.items.map((p) => (
                  <option key={p.id} value={p.id}>
                    {shown(p.name)} · {shown(p.path)}
                  </option>
                ))}
              </select>
            </label>
            {removed && <span>프로젝트를 다시 확인하세요.</span>}
            <AddDefinition key={target ?? ""} projectId={target} />
            <SaveSelection lib={lib} projectId={target} />
          </div>
          <div className={s.group}>
            <strong>선택한 자료로 새 작업</strong>
            <div className={s.line}>
              <Button disabled={!enabled} onClick={() => void launch("new")}>
                새 작업 만들기
              </Button>
              {opening.task && (
                <Button disabled={!enabled || !lib.sources.length} onClick={() => void launch("side")}>
                  보조 질문
                </Button>
              )}
            </div>
            {opening.task && (
              <div className={s.line}>
                <label>
                  인계받을 도구
                  <select
                    value={profile}
                    disabled={profiles.isFetching || lib.checking}
                    onChange={(e) => pick(e.target.value)}
                  >
                    <option value="">도구 선택</option>
                    {options.map((p) => (
                      <option value={p.id} key={p.id}>
                        {shown(p.label)}
                      </option>
                    ))}
                  </select>
                </label>
                <Button
                  disabled={!enabled || !lib.sources.length || !profile || !owner}
                  onClick={() => void launch("handover")}
                >
                  다른 도구에 인계
                </Button>
              </div>
            )}
            <p className={s.hint}>
              시작 화면에서 실제 작업 폴더와 도구, 권한을 정합니다. 보조 질문에는 원래 작업의 미전송 지시문이 들어가지
              않습니다.
            </p>
          </div>
          <div className={s.group}>
            <label>
              자료를 넣을 기존 작업
              <select value={taskId} disabled={append.busy} onChange={(e) => choose(e.target.value)}>
                <option value="">작업 선택</option>
                {active.map((t) => (
                  <option value={t.id} key={t.id}>
                    {shown(t.title)} · {shown(t.workdir)} · {shown(t.profile)}
                  </option>
                ))}
              </select>
            </label>
            <div className={s.line}>
              <Button
                disabled={
                  !lib.ready || !lib.sources.length || !chosen || append.busy || tasks.isFetching || tasks.isError
                }
                onClick={() => void append.add(taskId)}
              >
                현재 지시에 추가
              </Button>
              {parent && (
                <Button
                  disabled={!lib.ready || !lib.sources.length || append.busy || links.isError || links.isFetching}
                  onClick={() => void append.add(parent)}
                >
                  원래 작업의 지시에 추가
                </Button>
              )}
            </div>
            {append.error && <p role="alert">{append.error}</p>}
          </div>
          {(parent || !!links.data?.children.length) && (
            <div className={s.line}>
              {parent && (
                <Button size="sm" onClick={() => visit(parent)}>
                  원래 작업 열기
                </Button>
              )}
              {links.data?.children.map((child) => (
                <Button key={child.id} size="sm" onClick={() => visit(child.id)}>
                  {child.kind === "side" ? "보조 질문" : "인계한 작업"} ·{" "}
                  {shown(tasks.data?.items.find((t) => t.id === child.id)?.title ?? child.id)}
                </Button>
              ))}
            </div>
          )}
        </div>
      </Dialog>
      {append.dialog}
    </>
  );
}

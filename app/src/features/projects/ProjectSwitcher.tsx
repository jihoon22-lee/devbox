import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import type { Project } from "../../rpc/gen/rpc";
import { confirmPolicy, invalidateIfNewer, useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button, ConfirmDialog, Dialog, useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { openLaunched } from "../terminal/shellPanes";
import { AddProjectDialog } from "./AddProjectDialog";
import { ProjectCard } from "./ProjectCard";
import {
  isRegisteredProject,
  PROJECT_KEYS,
  ProjectDataBoundary,
  recordProjectRemoval,
  useProjectData,
} from "./ProjectData";
import { ProjectError } from "./ProjectError";
import s from "./Projects.module.css";
import { ScopeRow, scopeChoices } from "./ScopeRow";
import { scopeOf, useCurrentProject } from "./store";
import { useProjectTrust } from "./useProjectTrust";
export function ProjectSwitcher({
  open,
  onOpenChange,
  onLaunched,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onLaunched?: (result: Launched) => void;
}) {
  return open ? (
    <ProjectDataBoundary>
      <Switcher onOpenChange={onOpenChange} onLaunched={onLaunched} />
    </ProjectDataBoundary>
  ) : null;
}
type Launched = { terminals: number; agents: number; services: number };
function Switcher({
  onOpenChange,
  onLaunched,
}: {
  onOpenChange: (open: boolean) => void;
  onLaunched?: (result: Launched) => void;
}) {
  const list = useProjectData();
  const qc = useQueryClient();
  const remove = useRpcMutation("projects.remove");
  const favorite = useRpcMutation("projects.set_favorite");
  const launch = useRpcMutation("projects.launch");
  const summary = useRpcQuery("projects.summary", {}, { enabled: true, staleTime: 0, refetchInterval: 2000 });
  const trust = useProjectTrust(JSON.stringify(list.data?.items.map((project) => project.id) ?? []));
  const pending = remove.isPending || favorite.isPending || launch.isPending || trust.pending;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const locked = useRef(false);
  const [query, setQuery] = useState("");
  // Null until the user moves: the row then follows the scope, the query and a list that arrives late.
  const [active, setActive] = useState<number | null>(null);
  const [column, setColumn] = useState(0);
  const [adding, setAdding] = useState(false);
  const [confirm, setConfirm] = useState<Project | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const listId = useId();
  const normalized = query.trim().toLocaleLowerCase();
  const matches = (text: string) => text.toLocaleLowerCase().includes(normalized);
  const items = (list.data?.items ?? [])
    .filter((project) => !normalized || matches(`${project.name}\n${project.path}`))
    .toSorted((a, b) => Number(b.favorite) - Number(a.favorite));
  const scope = scopeOf(useCurrentProject());
  // Row indexes count the two scope rows first, then the filtered projects.
  const scopes = scopeChoices(scope);
  const count = scopes.length + items.length;
  const initial = () => {
    if (!normalized) return scope.kind === "all" && items.length ? scopes.length : 0;
    const named = scopes.findIndex((row) => matches(row.name));
    if (named >= 0) return named;
    return items.length ? scopes.length : -1;
  };
  const selected = active === null ? initial() : Math.min(active, count - 1);
  const [cellColumn, setCellColumn] = useState(0);
  const activeId = selected >= 0 ? `${listId}-${selected}-${cellColumn}` : undefined;
  useEffect(() => {
    const sync = () => {
      const count = document.getElementById(`${listId}-${selected}`)?.querySelectorAll('[role="gridcell"]').length ?? 1;
      setCellColumn(Math.min(column, count - 1));
    };
    sync();
    // Config responses can add/remove actions independently of the parent query.
    const grid = document.getElementById(listId);
    const observer = new MutationObserver(sync);
    if (grid) observer.observe(grid, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [column, selected, listId]);
  useEffect(() => {
    if (active !== null) setActive(selected);
  }, [active, selected]);
  useEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: "nearest" });
  }, [activeId]);
  const pick = (index: number) => {
    const row = scopes[index];
    const project = items[index - scopes.length];
    if (locked.current) return;
    if (row) row.choose();
    else if (project) useCurrentProject.getState().set(project.id);
    else return;
    onOpenChange(false);
  };
  const runLaunch = async (project: Project) => {
    if (locked.current) return;
    locked.current = true;
    const here = startedHere();
    try {
      if (
        !(await trust.ensure({ id: project.id, operation: "launch", agentId: null, worktrees: [], worktree: null })) ||
        !mounted.current ||
        !isRegisteredProject(qc, project.id)
      )
        return;
      const result = await launch.mutateAsync({ id: project.id });
      if (!mounted.current) return;
      openLaunched(result.terminalIds, result.rev, here() ? "focus" : "behind");
      useCurrentProject.getState().set(project.id);
      useToasts.getState().push({
        tone: "ok",
        title: `터미널 ${result.terminals}개 · 에이전트 ${result.agents}개 · 서비스 ${result.services}개를 시작했습니다`,
      });
      void qc.invalidateQueries({ queryKey: ["terminal.list"] });
      void qc.invalidateQueries({ queryKey: ["agents.list"] });
      void qc.invalidateQueries({ queryKey: ["projects.summary"] });
      onOpenChange(false);
      onLaunched?.(result);
    } catch {
      // Typed errors remain visible; a new click starts a fresh trust preview.
    } finally {
      locked.current = false;
    }
  };
  const toggleFavorite = (project: Project) => {
    if (locked.current) return;
    locked.current = true;
    favorite.mutate(
      { id: project.id, favorite: !project.favorite },
      {
        onSuccess: ({ rev }) => {
          void invalidateIfNewer(qc, PROJECT_KEYS, rev);
        },
        onSettled: () => {
          locked.current = false;
        },
      },
    );
  };
  const removeConfirmed = () => {
    if (!confirm || locked.current) return;
    const id = confirm.id;
    locked.current = true;
    setConfirm(null);
    remove.mutate(
      { id },
      {
        onSuccess: ({ rev }) => {
          recordProjectRemoval(qc, id, rev);
          if (useCurrentProject.getState().id === id) useCurrentProject.getState().set(undefined);
          void invalidateIfNewer(qc, PROJECT_KEYS, rev);
        },
        onSettled: () => {
          locked.current = false;
        },
      },
    );
  };
  return (
    <>
      <Dialog
        open
        onOpenChange={(open) => {
          if (!launch.isPending && !remove.isPending && !favorite.isPending) {
            trust.cancel();
            onOpenChange(open);
          }
        }}
        title="프로젝트"
        width={620}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          input.current?.focus();
        }}
        footer={
          <Button variant="primary" disabled={pending} onClick={() => setAdding(true)}>
            프로젝트 추가
          </Button>
        }
      >
        {favorite.error && <ProjectError error={favorite.error} />}
        {launch.error && <ProjectError error={launch.error} />}
        {trust.notice && <p role="alert">{trust.notice}</p>}
        {summary.error && <ProjectError error={summary.error} retry={() => void summary.refetch()} />}
        {remove.error && <ProjectError error={remove.error} />}
        {launch.isPending && <p role="status">시작 구성을 실행하는 중…</p>}
        {remove.isPending && <p role="status">프로젝트 제거 중…</p>}
        {list.isPending && <p role="status">프로젝트를 불러오는 중…</p>}
        {list.error && <ProjectError error={list.error} retry={() => void list.refetch()} />}
        <input
          ref={input}
          className={s.input}
          role="combobox"
          aria-expanded="true"
          aria-autocomplete="list"
          aria-haspopup="grid"
          aria-controls={listId}
          aria-describedby={`${listId}-keys`}
          aria-activedescendant={activeId}
          aria-label="프로젝트 검색"
          value={query}
          placeholder="이름이나 경로"
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(null);
            setColumn(0);
          }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.keyCode === 229) return;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              setActive(Math.max(0, Math.min(selected + (event.key === "ArrowDown" ? 1 : -1), count - 1)));
            }
            if (
              event.altKey &&
              !event.ctrlKey &&
              !event.metaKey &&
              !event.shiftKey &&
              (event.key === "ArrowLeft" || event.key === "ArrowRight")
            ) {
              event.preventDefault();
              const cells =
                document.getElementById(`${listId}-${selected}`)?.querySelectorAll('[role="gridcell"]').length ?? 1;
              if (selected >= 0) setActive(selected);
              setColumn(Math.max(0, Math.min(cellColumn + (event.key === "ArrowRight" ? 1 : -1), cells - 1)));
            }
            if (event.key === "Enter") {
              event.preventDefault();
              if (cellColumn === 0) pick(selected);
              else if (!locked.current) {
                const button = document.getElementById(activeId ?? "")?.querySelector<HTMLButtonElement>("button");
                if (button?.getAttribute("aria-haspopup") === "menu")
                  button.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
                else button?.click();
              }
            }
          }}
        />
        <p id={`${listId}-keys`} className={s.keyHint}>
          위아래 방향키로 프로젝트를, Alt+좌우 방향키로 동작을 선택하세요. Enter로 실행합니다.
        </p>
        <div
          id={listId}
          role="grid"
          aria-label="프로젝트 목록"
          className={s.list}
          onMouseDown={(event) => {
            // Composite popup focus stays in the combobox, including after a
            // mouse-opened confirmation closes, so arrow navigation continues.
            event.preventDefault();
            input.current?.focus();
          }}
        >
          {scopes.map((row, index) => (
            <ScopeRow
              key={row.name}
              name={row.name}
              description={row.description}
              current={row.current}
              rowId={`${listId}-${index}`}
              selected={index === selected}
              pending={pending}
              pick={() => pick(index)}
              activate={() => setActive(index)}
            />
          ))}
          {items.map((project, index) => (
            <ProjectCard
              key={project.id}
              project={project}
              summary={summary.data?.items.find((item) => item.id === project.id)}
              current={scope.kind === "project" && scope.id === project.id}
              rowId={`${listId}-${scopes.length + index}`}
              selected={scopes.length + index === selected}
              column={cellColumn}
              pending={pending}
              pick={() => pick(scopes.length + index)}
              activate={() => setActive(scopes.length + index)}
              restoreFocus={() => {
                if (input.current?.isConnected) input.current.focus();
              }}
              remove={() => {
                if (!locked.current && confirmPolicy("projects.remove") === "always") setConfirm(project);
              }}
              favorite={() => toggleFavorite(project)}
              launch={() => void runLaunch(project)}
            />
          ))}
        </div>
        {list.isSuccess && items.length === 0 && (
          <p>
            {query.trim() ? "일치하는 프로젝트가 없습니다." : "프로젝트가 없습니다. 프로젝트 추가로 폴더를 고르세요."}
          </p>
        )}
      </Dialog>
      {trust.dialog}
      <AddProjectDialog open={adding} onOpenChange={setAdding} />
      <ConfirmDialog
        open={confirm !== null}
        title="프로젝트 제거"
        body={`${confirm?.name ?? ""}을(를) devbox 목록에서만 지웁니다. 폴더와 파일은 그대로 둡니다.`}
        confirmLabel="프로젝트 제거"
        onCancel={() => {
          remove.reset();
          setConfirm(null);
        }}
        onConfirm={removeConfirmed}
      />
    </>
  );
}

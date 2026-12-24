/** 도구 목록: API 컬렉션 트리 · 웹훅 · 변환 도구 · 개발 환경 점검(01 §8.2). */
import type { CollectionRoot } from "../../rpc/gen/rpc";
import { Button } from "../../ui";
import s from "./api/Api.module.css";
import { CollectionTree } from "./api/CollectionTree";
import { EnvEditor } from "./api/EnvEditor";
import { useApiClosing } from "./api/editLock";
import { useApiTabs } from "./api/store";
import type { ToolsSearch } from "./search";
import { openTools } from "./toolsView";
import { CATALOG } from "./transforms/catalog";

/** 검색값 `root`(`personal` 또는 프로젝트 id) → 컬렉션 루트. */
export function rootOf(id: string | undefined): CollectionRoot {
  return id && id !== "personal" ? { kind: "project", projectId: id } : { kind: "personal" };
}

export function ToolsList({
  projectId,
  environmentRoot,
}: {
  projectId: string | undefined;
  /** A displayed runner owns its route root independently of the retained request tab. */
  environmentRoot?: CollectionRoot;
}) {
  const personal: CollectionRoot = { kind: "personal" };
  const project: CollectionRoot | undefined = projectId ? { kind: "project", projectId } : undefined;
  const activeRoot = useApiTabs((state) => state.tabs.find((tab) => tab.key === state.active)?.root);
  const environment = useApiTabs((state) => state.environment);
  const envRoot = environmentRoot ?? activeRoot ?? project ?? personal;
  // The focus stays in the list: the pane only shows what was chosen.
  const show = (search: ToolsSearch) => void openTools(search, { show: "visible" });
  return (
    <div>
      <section className={s.group} aria-labelledby="tools-api" inert={useApiClosing()}>
        <h2 id="tools-api">API 컬렉션</h2>
        <div className={s.bar}>
          <Button
            size="sm"
            onClick={() => {
              useApiTabs.getState().openNew(project ?? personal);
              show({ view: "api" });
            }}
          >
            새 요청
          </Button>
          <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "import" })}>
            가져오기
          </Button>
          <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "websocket" })}>
            WebSocket
          </Button>
          <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "sse" })}>
            SSE
          </Button>
          <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "grpc" })}>
            gRPC
          </Button>
          <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "mcp" })}>
            MCP 서버 시험
          </Button>
        </div>
        <h3 className={s.muted}>개인</h3>
        <CollectionTree root={personal} label="개인 컬렉션" />
        <Button size="sm" variant="ghost" onClick={() => show({ view: "api", tool: "runner", root: "personal" })}>
          개인 컬렉션 실행
        </Button>
        {project && (
          <>
            <h3 className={s.muted}>프로젝트</h3>
            <CollectionTree root={project} label="프로젝트 컬렉션" />
            <Button
              size="sm"
              variant="ghost"
              onClick={() => show({ view: "api", tool: "runner", root: project.projectId })}
            >
              프로젝트 컬렉션 실행
            </Button>
          </>
        )}
        <details>
          <summary>환경 · {environment?.name ?? "없음"}</summary>
          {/* 편집 상태는 루트별로 EnvEditor store에 남으므로 루트가 바뀌어 다시 그려져도 잃지 않는다. */}
          <EnvEditor key={JSON.stringify(envRoot)} root={envRoot} />
        </details>
      </section>
      <section className={s.group} aria-labelledby="tools-webhooks">
        <h2 id="tools-webhooks">웹훅</h2>
        <Button size="sm" variant="ghost" onClick={() => show({ view: "webhooks" })}>
          웹훅 열기
        </Button>
      </section>
      <section className={s.group} aria-labelledby="tools-transforms">
        <h2 id="tools-transforms">변환 도구</h2>
        <Button size="sm" variant="ghost" onClick={() => show({ view: "transforms" })}>
          변환 도구 열기
        </Button>
        <details>
          <summary>변환 도구 목록</summary>
          {CATALOG.map((tool) => (
            <Button key={tool.id} size="sm" variant="ghost" onClick={() => show({ view: "transforms", tool: tool.id })}>
              {tool.group} · {tool.name}
            </Button>
          ))}
        </details>
      </section>
      <section className={s.group} aria-labelledby="tools-env">
        <h2 id="tools-env">개발 환경 점검</h2>
        <Button size="sm" variant="ghost" onClick={() => show({ view: "env" })}>
          점검 열기
        </Button>
      </section>
    </div>
  );
}

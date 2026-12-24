/** The one tools pane: the API workspace and its clients, webhooks, converters and diagnostics. */
import { lazy, Suspense, useEffect, useLayoutEffect } from "react";
import { useCurrentProject } from "../projects/store";
import { DiagnosticsSettings } from "../settings/DiagnosticsSettings";
import { ApiWorkspace } from "./api/ApiWorkspace";
import { useApiBackend } from "./api/backend";
import { useApiClosing } from "./api/editLock";
import { GrpcPanel } from "./api/grpc/GrpcPanel";
import { ImportDialog } from "./api/ImportDialog";
import { McpPanel } from "./api/mcp/McpPanel";
import { RunnerView } from "./api/RunnerView";
import { SsePanel } from "./api/realtime/SsePanel";
import { WsPanel } from "./api/realtime/WsPanel";
import { rootKey, useApiTabs } from "./api/store";
import { useCollectionRevision } from "./api/useCollections";
import { rootOf } from "./ToolsList";
import { takeWaiting, useToolsView } from "./toolsView";
import { WebhooksPanel } from "./webhooks/WebhooksPanel";

const TransformsPage = lazy(() =>
  import("./transforms/TransformsPage").then((module) => ({ default: module.TransformsPage })),
);

/** Opens the request file an address named, once. */
function useNamedFile() {
  const backend = useApiBackend();
  const named = useToolsView((state) => state.path);
  const revision = useCollectionRevision();
  const closing = useApiClosing();
  // A failed read stays named and is tried again after Welcome, but a later
  // refresh never selects an opened path over the user's current tab.
  useEffect(() => {
    if (closing || !named || named.tried === revision) return;
    let live = true;
    const root = rootOf(named.root);
    backend.read(root, named.path).then(
      (file) => {
        if (!live) return;
        const key = useApiTabs.getState().openFile(root, named.path, file.text, file.digest, file.reviewed);
        if (key !== undefined) useToolsView.setState({ path: undefined });
        else named.tried = revision;
      },
      () => {
        named.tried = revision;
      },
    );
    return () => {
      live = false;
    };
  }, [backend, named, revision, closing]);
}

export function ToolsPane() {
  useLayoutEffect(takeWaiting, []);
  useNamedFile();
  const { view = "api", tool, root } = useToolsView((state) => state.view);
  const show = useToolsView((state) => state.show);
  const projectId = useCurrentProject((state) => state.id) ?? undefined;
  const roots = [
    ...(projectId ? [{ id: projectId, label: "프로젝트 컬렉션", root: { kind: "project" as const, projectId } }] : []),
    { id: "personal", label: "개인 컬렉션", root: { kind: "personal" as const } },
  ];
  const runnerRoot = view === "api" && tool === "runner" ? rootOf(root) : undefined;
  const body =
    view === "webhooks" ? (
      <WebhooksPanel openApi={() => show({ view: "api" })} />
    ) : view === "transforms" ? (
      <Suspense fallback={<p>변환 도구를 여는 중…</p>}>
        <TransformsPage toolId={tool} onSelect={(next) => show({ view: "transforms", tool: next })} />
      </Suspense>
    ) : view === "env" ? (
      <DiagnosticsSettings />
    ) : runnerRoot ? (
      <RunnerView key={rootKey(runnerRoot)} root={runnerRoot} />
    ) : tool === "websocket" ? (
      <WsPanel />
    ) : tool === "sse" ? (
      <SsePanel />
    ) : tool === "grpc" ? (
      <GrpcPanel roots={roots} />
    ) : tool === "mcp" ? (
      <McpPanel roots={roots} />
    ) : (
      <ApiWorkspace />
    );
  return (
    <>
      {body}
      <ImportDialog
        open={view === "api" && tool === "import"}
        onOpenChange={(open) => !open && show({ view: "api" })}
        roots={roots}
      />
    </>
  );
}

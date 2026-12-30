/** The one tools pane: the API workspace and its clients, webhooks, converters and diagnostics. */
import { lazy, Suspense, useEffect, useLayoutEffect, useState } from "react";
import { deferredScreen } from "../../ui/deferredScreen";
import { useCurrentProject } from "../projects/store";
import { useApiBackend } from "./api/backend";
import { useApiClosing } from "./api/editLock";
import { ImportDialog } from "./api/ImportDialog";
import { rootKey, useApiTabs } from "./api/store";
import { useCollectionRevision } from "./api/useCollections";
import { rootOf } from "./ToolsList";
import { takeWaiting, useToolsView } from "./toolsView";
// Mount the listener query together with its route, before RPC readiness is announced.
import { WebhooksPanel } from "./webhooks/WebhooksPanel";

const ApiWorkspace = deferredScreen("API 요청", async () => (await import("./api/ApiWorkspace")).ApiWorkspace);
const WsPanel = deferredScreen("WebSocket", async () => (await import("./api/realtime/WsPanel")).WsPanel);
const SsePanel = deferredScreen("SSE", async () => (await import("./api/realtime/SsePanel")).SsePanel);
const GrpcPanel = deferredScreen("gRPC", async () => (await import("./api/grpc/GrpcPanel")).GrpcPanel);
const McpPanel = deferredScreen("MCP", async () => (await import("./api/mcp/McpPanel")).McpPanel);
const RunnerView = deferredScreen("실행기", async () => (await import("./api/RunnerView")).RunnerView);
const DiagnosticsSettings = deferredScreen(
  "개발 환경 점검",
  async () => (await import("../settings/DiagnosticsSettings")).DiagnosticsSettings,
);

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
  const importing = view === "api" && tool === "import";
  // Capture the current collection on first open and retain the draft on dismissal.
  const [opened, setOpened] = useState(importing);
  if (importing && !opened) setOpened(true);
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
      {opened && (
        <ImportDialog open={importing} onOpenChange={(open) => !open && show({ view: "api" })} roots={roots} />
      )}
    </>
  );
}

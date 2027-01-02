import { useEffect, useState } from "react";
import { NativeCaptureSession } from "./features/capture/CaptureSession";
import { DocumentCloseDialog } from "./features/documents/DocumentCloseDialog";
import { CellCloseDialog } from "./features/notes/database/CellCloseDialog";
import { ApiQuitDialog } from "./features/tools/api/quitGuard";
import { RpcClient, type Transport } from "./rpc/client";
import { RpcProvider } from "./rpc/RpcProvider";
import { tauriTransport } from "./rpc/transport-tauri";
import { wsTransport } from "./rpc/transport-ws";
import { readAutomation } from "./shell/automationStatus";
import { ConnectionGate } from "./shell/ConnectionGate";
import { NativeMainController } from "./shell/NativeMainController";
import { NativeQuitPreparation } from "./shell/NativeQuitPreparation";
import { useNativeRuntime } from "./shell/nativeRuntime";
import { Shell } from "./shell/Shell";
import type { MainStartup } from "./startup";
import { Button, ErrorState, TooltipProvider } from "./ui";

declare const __APP_VERSION__: string;
export async function pickTransport(
  search = location.search,
  fallback = import.meta.env.VITE_DEVBOX_WS,
): Promise<Transport> {
  if ("__TAURI_INTERNALS__" in window) return tauriTransport();
  const candidate = new URLSearchParams(search).get("gateway") ?? fallback;
  if (!candidate) throw new Error("gateway_missing");
  const url = new URL(candidate);
  if (!["ws:", "wss:"].includes(url.protocol)) throw new Error("gateway_invalid");
  return wsTransport(url.href);
}
export function App({
  loadTransport = pickTransport,
  startup,
}: {
  loadTransport?: () => Promise<Transport>;
  startup?: MainStartup;
}) {
  const native = "__TAURI_INTERNALS__" in window;
  const [ready, setReady] = useState(false);
  if (native)
    return (
      <>
        <NativeQuitPreparation />
        <DocumentCloseDialog />
        <CellCloseDialog />
        <ApiQuitDialog />
        <NativeMainController ready={ready} />
        <NativeCaptureSession>
          <ConnectionGate startup={startup} onReady={() => setReady(true)}>
            {(instance) =>
              startup && loadTransport === pickTransport ? (
                <MainSession key={instance} instance={instance} />
              ) : (
                <ConnectedApp loadTransport={loadTransport} instance={instance} native />
              )
            }
          </ConnectionGate>
        </NativeCaptureSession>
      </>
    );
  return (
    <>
      <DocumentCloseDialog />
      <ConnectedApp
        loadTransport={loadTransport}
        instance={import.meta.env.VITE_DEVBOX_INSTANCE ?? "dev"}
        native={false}
      />
    </>
  );
}
function MainSession({ instance }: { instance: string }) {
  // The native transport and client only allocate local state. RpcProvider still
  // starts the transport after the shell mounts and stops it on cleanup.
  const [client] = useState(
    () => new RpcClient(tauriTransport(), { version: __APP_VERSION__, instance, client: "app" }),
  );
  return <ConnectedShell client={client} />;
}

function ConnectedApp({
  loadTransport,
  instance,
  native,
}: {
  loadTransport: () => Promise<Transport>;
  instance: string;
  native: boolean;
}) {
  const [attempt, setAttempt] = useState(0);
  const [client, setClient] = useState<RpcClient | null>(null);
  const [failed, setFailed] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: an explicit retry restarts initialization.
  useEffect(() => {
    let cancelled = false;
    let owned: Transport | undefined;
    setClient(null);
    setFailed(false);
    void Promise.resolve()
      .then(() => loadTransport())
      .then((transport) => {
        if (cancelled) {
          transport.close();
          return;
        }
        owned = transport;
        setClient(
          new RpcClient(transport, {
            version: __APP_VERSION__,
            instance,
            client: native ? "app" : "dev",
          }),
        );
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
      owned?.close();
    };
  }, [loadTransport, attempt, instance, native]);
  if (failed)
    return (
      <ErrorState
        title={
          native
            ? "연결을 준비하지 못했습니다. 다시 시도하세요."
            : "연결을 준비하지 못했습니다. 개발 연결 주소를 확인하세요."
        }
        diagnosticId="app.transport_startup"
        action={<Button onClick={() => setAttempt((value) => value + 1)}>다시 시도</Button>}
      />
    );
  if (!client) return <p role="status">연결을 준비하고 있습니다</p>;
  return <ConnectedShell client={client} />;
}

function ConnectedShell({ client }: { client: RpcClient }) {
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const query = () => readAutomation(client);
    useNativeRuntime.setState({ readAutomation: query });
    return () => {
      if (useNativeRuntime.getState().readAutomation === query) useNativeRuntime.setState({ readAutomation: null });
    };
  }, [client]);
  return (
    <TooltipProvider>
      <RpcProvider client={client}>
        <Shell />
      </RpcProvider>
    </TooltipProvider>
  );
}

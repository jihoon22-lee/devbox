import type { PortInfo, ProcessInfo } from "../../rpc/gen/rpc";
import { openExternal } from "../../shell/external";
import { Badge, Button, useToasts } from "../../ui";
import { shown } from "../agents/chat/unseen";
import { useRowOrder } from "../rowOrder";
import { focusTableOnRemoval, OwnerLink, useOwnerMenu } from "./OwnerLink";
import { type ProcessTarget, TerminateButton } from "./ProcessTermination";
import { portOwner } from "./portOwner";

const focusSectionOnRemoval = (table: HTMLTableElement | null) => () => {
  if (table?.contains(document.activeElement)) table.closest("section")?.focus();
};

type Actions = { busy: boolean; request: (target: ProcessTarget) => void };
/** Use loopback for wildcard bindings; only numeric host addresses from the port snapshot. */
export function portBrowserUrl(port: Pick<PortInfo, "proto" | "addr" | "port">): string | undefined {
  if (port.proto !== "tcp" || !Number.isInteger(port.port) || port.port < 1 || port.port > 65535) return;
  const addr = port.addr === "0.0.0.0" ? "127.0.0.1" : port.addr === "::" ? "::1" : port.addr;
  if (addr.includes(":")) {
    if (!/^[0-9a-fA-F:.]+$/.test(addr)) return;
  } else if (!/^\d{1,3}(\.\d{1,3}){3}$/.test(addr) || addr.split(".").some((part) => Number(part) > 255)) return;
  try {
    return new URL(`http://${addr.includes(":") ? `[${addr}]` : addr}:${port.port}`).href.replace(/\/$/, "");
  } catch {
    return;
  }
}
/** The current project's ports first; the snapshot's order is kept inside each group. */
export function PortsTable({ ports, actions, projectId }: { ports: PortInfo[]; actions: Actions; projectId?: string }) {
  const menu = useOwnerMenu();
  const mine = (port: PortInfo) => projectId !== undefined && port.projectId === projectId;
  const ordered = [...ports].sort((a, b) => Number(mine(b)) - Number(mine(a)));
  return (
    <>
      <table ref={focusSectionOnRemoval} tabIndex={-1}>
        <thead>
          <tr>
            <th>포트</th>
            <th>프로토콜</th>
            <th>주소</th>
            <th>프로세스</th>
            <th>PID</th>
            <th>실행</th>
            <th>동작</th>
          </tr>
        </thead>
        <tbody>
          {ordered.map((port) => {
            const url = portBrowserUrl(port);
            const owner = portOwner(port);
            const target =
              port.proto === "tcp" &&
              port.pid &&
              port.pid > 1 &&
              port.startTimeMs != null &&
              !port.containerId &&
              !port.publishedBy
                ? {
                    pid: port.pid,
                    name: port.process ?? "이름 없음",
                    startTimeMs: port.startTimeMs,
                    listener: { addr: port.addr, port: port.port },
                  }
                : undefined;
            return (
              <tr
                ref={focusTableOnRemoval}
                key={JSON.stringify([
                  port.proto,
                  port.addr,
                  port.port,
                  port.pid,
                  port.startTimeMs,
                  port.runId,
                  port.containerId,
                  port.publishedBy,
                ])}
              >
                <td>
                  {port.port}
                  {mine(port) && (
                    <>
                      {" "}
                      <Badge tone="info">현재 프로젝트</Badge>
                    </>
                  )}
                </td>
                <td>{port.proto}</td>
                <td>
                  <bdi>{shown(port.addr)}</bdi>
                </td>
                <td>
                  <bdi>{shown(port.process ?? "—")}</bdi>
                </td>
                <td>{port.pid ?? "—"}</td>
                <td>
                  {owner ? (
                    <OwnerLink owner={owner} subject={`포트 ${port.port}`} menu={menu} />
                  ) : (
                    <span title="어느 실행이나 컨테이너의 포트인지 확인하지 못했습니다.">확인되지 않음</span>
                  )}
                </td>
                <td>
                  <Button
                    size="sm"
                    disabled={!url}
                    aria-label={`포트 ${port.port} 브라우저로 열기`}
                    onClick={() =>
                      url &&
                      void openExternal(url).catch(() =>
                        useToasts.getState().push({ tone: "danger", title: "브라우저를 열지 못했습니다" }),
                      )
                    }
                  >
                    브라우저로 열기
                  </Button>
                  <TerminateButton target={target} busy={actions.busy} onRequest={actions.request} />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {menu.element}
    </>
  );
}
const processKey = (process: ProcessInfo) => `${process.pid}:${process.startTimeMs}`;
export function ProcessesTable({ processes, actions }: { processes: ProcessInfo[]; actions: Actions }) {
  const menu = useOwnerMenu();
  const order = useRowOrder(processes, processKey);
  return (
    <>
      <table ref={focusSectionOnRemoval} tabIndex={-1}>
        <thead>
          <tr>
            <th>프로세스</th>
            <th>PID</th>
            <th>작업 폴더</th>
            <th>프로젝트</th>
            <th>실행</th>
            <th>CPU</th>
            <th>메모리</th>
            <th>동작</th>
          </tr>
        </thead>
        <tbody {...order.handlers}>
          {order.rows.map((process) => {
            const owner = portOwner(process);
            return (
              <tr ref={focusTableOnRemoval} key={processKey(process)}>
                <td>
                  <bdi>{shown(process.name)}</bdi>
                </td>
                <td>{process.pid}</td>
                <td>{process.cwd ?? "—"}</td>
                <td>{process.projectId ?? (process.runId ? "개인" : "—")}</td>
                <td>{owner ? <OwnerLink owner={owner} subject={`PID ${process.pid}`} menu={menu} /> : "—"}</td>
                <td>{process.cpuPercent.toFixed(1)}%</td>
                <td>{(process.rssBytes / 1048576).toFixed(1)} MiB</td>
                <td>
                  <TerminateButton
                    target={process.pid > 1 ? process : undefined}
                    busy={actions.busy}
                    onRequest={actions.request}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {order.controls}
      {menu.element}
    </>
  );
}

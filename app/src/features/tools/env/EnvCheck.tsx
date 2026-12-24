import { useRpcQuery } from "../../../rpc/query";
import { QueryResult } from "../../settings/QueryResult";
import { NativeMaintenance } from "./NativeMaintenance";
import { SupportBundle } from "./SupportBundle";
import { ToolList } from "./ToolList";

export function EnvCheck() {
  const doctor = useRpcQuery("system.doctor", {});
  const info = useRpcQuery("system.info", {});
  const diagnostics = useRpcQuery("tools.diagnostics", {});
  // A later check that fails keeps what was read; the list says so.
  const failed = doctor.error && !doctor.data ? doctor : info.error ? info : diagnostics;
  return (
    <>
      <QueryResult
        pending={doctor.isPending || info.isPending || diagnostics.isPending}
        error={failed.error}
        retry={() => void failed.refetch()}
      >
        {doctor.data && info.data && diagnostics.data && (
          <>
            <section aria-label="데몬 상태">
              <h3>데몬 상태</h3>
              <p>
                {info.data.version} · {info.data.instance} · PID {info.data.pid}
              </p>
              <p>
                로그 위치: <code>{diagnostics.data.logDir}</code>
              </p>
            </section>
            <ToolList />
            <SupportBundle />
          </>
        )}
      </QueryResult>
      {/* Native only: a daemon that does not answer can still be redeployed and restarted. */}
      <NativeMaintenance />
    </>
  );
}

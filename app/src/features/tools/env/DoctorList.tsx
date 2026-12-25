import { useState } from "react";
import type { Check } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { Button, StatusDot } from "../../../ui";
import { InstallResult } from "./InstallResult";
import type { ExecutablePlan } from "./installAction";
import { useInstall } from "./useInstall";

function CheckRow({
  check,
  busy,
  install,
  manual,
}: {
  check: Check;
  busy: boolean;
  install: (plan: ExecutablePlan) => void;
  manual: (text: string) => void;
}) {
  const query = useRpcQuery("tools.install_command", { id: check.id });
  const plan = query.data;
  const title = plan?.kind === "wsl" ? plan.title : "Docker Desktop 설치";
  return (
    <li style={{ display: "flex", gap: "var(--space-2)", flexWrap: "wrap", marginBottom: "var(--space-2)" }}>
      <StatusDot
        tone={check.status === "ok" ? "ok" : check.status === "warn" ? "warn" : "danger"}
        label={check.status === "ok" ? "정상" : check.status === "warn" ? "주의" : "실패"}
      />
      <span>{check.message}</span>
      {check.fix && <code>{check.fix}</code>}
      {plan && (plan.kind === "wsl" || plan.kind === "windows") && (
        <Button disabled={busy} aria-label={title} onClick={() => install({ ...plan })}>
          설치
        </Button>
      )}
      {plan?.kind === "manual" && (
        <Button disabled={busy} onClick={() => manual(plan.text)}>
          설치 안내
        </Button>
      )}
    </li>
  );
}
/** The checks that belong to no tool card. */
export function DoctorList({ checks }: { checks: Check[] }) {
  const install = useInstall();
  const [guide, setGuide] = useState("");
  const attention = [
    ...checks.filter((check) => check.status === "fail"),
    ...checks.filter((check) => check.status === "warn"),
  ];
  const healthy = checks.filter((check) => check.status === "ok");
  return (
    <>
      <ul style={{ listStyle: "none", padding: 0 }}>
        {attention.map((check) => (
          <CheckRow key={check.id} check={check} busy={install.busy} install={install.ask} manual={setGuide} />
        ))}
      </ul>
      {healthy.length > 0 && (
        <details>
          <summary>정상 항목 {healthy.length}개</summary>
          <ul>
            {healthy.map((check) => (
              <li key={check.id}>
                <StatusDot tone="ok" label="정상" /> {check.message}
              </li>
            ))}
          </ul>
        </details>
      )}
      {checks.length === 0 && <p>점검 항목이 없습니다</p>}
      {guide && <p role="status">{guide}</p>}
      <InstallResult install={install} />
      {install.dialog}
    </>
  );
}

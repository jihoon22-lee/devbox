import { useEffect } from "react";
import { ProblemsPanel } from "../features/problems/ProblemsPanel";
import { BottomLogs } from "../features/runs/BottomLogs";
import { BottomTerminal } from "../features/terminal/BottomTerminal";
import { registerBottomTab } from "./BottomPanel";
import type { buildRouter } from "./router";

export function useBottomTabs(router: ReturnType<typeof buildRouter>) {
  useEffect(() => registerBottomTab({ id: "terminal", label: "터미널", render: () => <BottomTerminal /> }), []);
  useEffect(
    () =>
      registerBottomTab({
        id: "logs",
        label: "로그",
        render: () => (
          <BottomLogs
            onOpenCode={(key, location) => void router.navigate({ to: "/source", search: { ...key, ...location } })}
          />
        ),
      }),
    [router],
  );
  useEffect(
    () =>
      registerBottomTab({
        id: "problems",
        label: "문제",
        render: () => (
          <ProblemsPanel
            onOpenCode={(key, location) => void router.navigate({ to: "/source", search: { ...key, ...location } })}
          />
        ),
      }),
    [router],
  );
}

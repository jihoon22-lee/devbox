import { useEffect } from "react";
import { ProblemsPanel } from "../features/problems/ProblemsPanel";
import { BottomLogs } from "../features/runs/BottomLogs";
import { openFile } from "../features/source/openFile";
import { BottomTerminal } from "../features/terminal/BottomTerminal";
import type { DocKey } from "../rpc/gen/rpc";
import { registerBottomTab } from "./BottomPanel";

const openCode = (key: DocKey, { line, column = 1 }: { line: number; column?: number }) =>
  void openFile(key, { location: { line, column } });

export function useBottomTabs() {
  useEffect(() => registerBottomTab({ id: "terminal", label: "터미널", render: () => <BottomTerminal /> }), []);
  useEffect(
    () => registerBottomTab({ id: "logs", label: "로그", render: () => <BottomLogs onOpenCode={openCode} /> }),
    [],
  );
  useEffect(
    () => registerBottomTab({ id: "problems", label: "문제", render: () => <ProblemsPanel onOpenCode={openCode} /> }),
    [],
  );
}

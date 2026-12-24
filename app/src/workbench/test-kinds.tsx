import { act, render } from "@testing-library/react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { AgentDataProvider } from "../features/agents/AgentData";
import { ProjectWire } from "../features/projects/test-wire";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { Area } from "./Area";
import type { PaneKinds } from "./kinds";
import { changeLayout } from "./store";

/** Three fake kinds: `run`, `agent` and `terminal`. Each pane is an input, and its mounts are counted. */
export const mounts = new Map<string, number>();

function Fake({ name }: { name: string }) {
  // The name at the mount: a retarget renames the screen without mounting it again.
  const first = useRef(name);
  useEffect(() => {
    mounts.set(first.current, (mounts.get(first.current) ?? 0) + 1);
  }, []);
  return <input aria-label={`${name} 입력`} />;
}
export const fakeKinds: PaneKinds = {
  run: { icon: <i />, render: (target) => <Fake name={target.id} /> },
  agent: { icon: <i />, render: (target) => <Fake name={target.id} /> },
  terminal: { icon: <i />, render: (target) => <Fake name={target.id} /> },
};

/** `Area` names its tabs from the daemon: a connection that answers nothing but the hello. */
export function Wired({ children }: { children: ReactNode }) {
  const [client] = useState(() => new ProjectWire().client);
  return (
    <RpcProvider client={client}>
      {/* The first screen lists the tasks. */}
      <AgentDataProvider>{children}</AgentDataProvider>
    </RpcProvider>
  );
}
export const renderArea = (kinds: PaneKinds = fakeKinds) =>
  render(
    <Wired>
      <TooltipProvider>
        <Area kinds={kinds} />
      </TooltipProvider>
    </Wired>,
  );

export const change = (next: Parameters<typeof changeLayout>[0]) => act(() => void changeLayout(next));
export const run = (id: string) => ({ kind: "run", id }) as const;
export const section = (key: string) => document.querySelector<HTMLElement>(`[data-pane-target="${key}"]`);

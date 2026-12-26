import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Check, ToolCheck, ToolPlace } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire, projects } from "../../projects/test-wire";
import { EnvCheck } from "./EnvCheck";

export const found = (path: string): ToolPlace => ({ state: "found", path });
export const toolRow = (name: string, patch: Partial<ToolCheck> = {}, check: Partial<Check> = {}): Check => ({
  id: `tool.${name}`,
  status: "ok",
  message: `${name} 사용 가능`,
  fix: null,
  tool: {
    result: "ok",
    login: found(`/usr/bin/${name}`),
    interactive: found(`/usr/bin/${name}`),
    runs: "login",
    version: "1.0.0",
    ...patch,
  },
  ...check,
});
export const plainRow = (id: string): Check => ({ id, status: "ok", message: `${id} 확인`, fix: null });

/** Answers what every test reads alike; `system.doctor` and the actions are answered by the test. */
export class EnvWire extends ProjectWire {
  override capabilities = null;
  profiles = [
    { id: "claude", label: "Claude Code", command: "claude", hooks: "claude" },
    { id: "codex", label: "Codex", command: "codex", hooks: "codex" },
    { id: "other-oc", label: "Other", command: "wrapper", hooks: "opencode" },
    { id: "opencode", label: "opencode", command: "opencode", hooks: "opencode" },
    { id: "antigravity", label: "Antigravity", command: "agy", hooks: "antigravity" },
  ];
  override send(frame: Uint8Array) {
    super.send(frame);
    const msg = this.sent.at(-1) as { type: string; id: number; method: string };
    if (msg.type !== "request") return;
    const result = {
      "system.info": { version: "1.0.0-dev", instance: "test", pid: 1, homeDir: "/fixture" },
      "tools.diagnostics": { logDir: "/fixture/logs" },
      "agents.profiles": { items: this.profiles },
      "projects.list": { rev: "1", items: projects },
      "tools.install_command": {
        kind: "wsl",
        title: "도구 설치",
        command: "install",
        shellCommand: "bash -lc 'install'",
      },
    }[msg.method];
    if (result) queueMicrotask(() => this.deliver({ type: "response", id: msg.id, result }));
  }
  refuse(method: string, code: string) {
    this.deliver({ type: "response", id: this.request(method, -1).id, error: { code } });
  }
}

export async function showEnv(checks: Check[], { screens = 1 } = {}) {
  const wire = new EnvWire();
  const user = userEvent.setup();
  const view = render(
    <RpcProvider client={wire.client}>
      {Array.from({ length: screens }, (_, index) => (
        <div key={index} data-testid={`screen-${index}`}>
          <EnvCheck />
        </div>
      ))}
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("system.doctor")).toHaveLength(1));
  await act(async () => wire.reply("system.doctor", { checks }));
  await screen.findAllByRole("region", { name: "환경 점검" });
  const answer = async (method: string, result: unknown) => {
    await act(async () => wire.reply(method, result));
  };
  return { wire, user, view, answer };
}
export const card = (name: string) => screen.getByRole("article", { name });
export const inCard = (name: string) => within(card(name));

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { Delegation } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { StartWire } from "../start/start-wire";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { DelegationDialog } from "./DelegationDialog";

test.each([true, false])(
  "uncertain usage hides the local counter and only permits revocation (enabled=%s)",
  async (enabled) => {
    const wire = new StartWire({});
    const task = chatTask("fork");
    const chat = conversation(task.id, { generation: 7, delegates: enabled, tool: "codex" });
    const now: Delegation = {
      version: 4,
      enabled,
      pairs: [],
      used: 1,
      limit: 3,
      runningLimit: 2,
      step: enabled ? null : "edits",
      link: enabled ? "on" : "off",
      refused: null,
      budgetUncertain: true,
    };
    wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
    wire.answers["agents.delegation"] = () => ({ result: now });
    wire.answers["agents.set_delegation"] = () => ({ result: { ...now, enabled: false, version: 5 } });
    const onClose = vi.fn();
    render(
      <RpcProvider client={wire.client}>
        <DelegationDialog of={{ task, chat }} onClose={onClose} />
      </RpcProvider>,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("지금까지 맡긴 작업 수를 확인하지 못해");
    expect(screen.queryByText(/권한을 먼저 선택|번 남았습니다/)).toBeNull();
    expect(screen.queryByRole("checkbox", { name: "작업 위임 켜기" })).toBeNull();
    expect(wire.requests("agents.set_delegation")).toHaveLength(0);
    if (enabled) {
      fireEvent.click(screen.getByRole("button", { name: "작업 위임 끄기" }));
      await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
      expect(wire.requests("agents.set_delegation")).toHaveLength(1);
      expect(wire.request("agents.set_delegation").params).toMatchObject({
        id: task.id,
        generation: 7,
        version: 4,
        enabled: false,
        pairs: [],
      });
    } else {
      expect(screen.getByRole("button", { name: "저장" })).toBeDisabled();
      expect(screen.queryByRole("button", { name: "작업 위임 끄기" })).toBeNull();
    }
  },
);

import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useRef } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useNativeRuntime } from "../../shell/nativeRuntime";
import { watchInput } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { ProjectWire } from "../projects/test-wire";
import { BottomTerminal } from "./BottomTerminal";
import type { TerminalViewProps } from "./TerminalView";

const terminal = vi.hoisted(() => {
  let release!: () => void;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release };
});
vi.mock("./TerminalView", async () => {
  await terminal.ready;
  return {
    TerminalView({ focusRequest, mayFocus }: TerminalViewProps) {
      const area = useRef<HTMLTextAreaElement>(null);
      useEffect(() => {
        if (focusRequest !== undefined && mayFocus?.()) area.current?.focus();
      }, [focusRequest, mayFocus]);
      return <textarea ref={area} aria-label="하단 입력" />;
    },
  };
});

test("the bottom shortcut respects a move inside the same pane during the first terminal import", async () => {
  const wire = new ProjectWire();
  const stop = watchInput(window);
  try {
    openTarget({ kind: "terminal", id: "active" });
    localStorage.setItem("devbox.bottomTerminal.none", "bottom");
    render(
      <RpcProvider client={wire.client}>
        <div data-pane-target="terminal:active">
          <button type="button">본문</button>
          <input aria-label="다음 지시" />
        </div>
        <BottomTerminal />
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
    await userEvent.click(screen.getByRole("button", { name: "본문" }));
    act(() => useNativeRuntime.setState({ bottomFocus: 1 }));
    await act(async () =>
      wire.reply("terminal.list", { rev: "1", items: [{ id: "bottom", alive: true, projectId: null }] }),
    );
    await screen.findByText("터미널 화면을 여는 중…");
    const field = screen.getByLabelText("다음 지시");
    await userEvent.click(field);
    await act(async () => {
      terminal.release();
      await vi.dynamicImportSettled();
    });
    const bottom = await screen.findByLabelText("하단 입력");
    expect(field).toHaveFocus();
    act(() => useNativeRuntime.setState({ bottomFocus: 2 }));
    expect(bottom).toHaveFocus();
  } finally {
    stop();
  }
});

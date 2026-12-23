import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode, useRef, useState } from "react";
import { restoreUiScale, setUiScale } from "../features/settings/preferences";
import dialogStyles from "./Dialog.module.css";
import {
  Banner,
  Button,
  ConfirmDialog,
  Dialog,
  EmptyState,
  ErrorState,
  IconButton,
  Kbd,
  Menu,
  StatusDot,
  Tooltip,
  TooltipProvider,
} from "./index";

test("buttons support keyboard activation and native disabled behavior", async () => {
  const user = userEvent.setup();
  const click = vi.fn();
  const submit = vi.fn((event: React.FormEvent) => event.preventDefault());
  render(
    <form onSubmit={submit}>
      <Button onClick={click}>저장</Button>
      <Button disabled onClick={click}>
        삭제
      </Button>
    </form>,
  );
  await user.tab();
  await user.keyboard("{Enter} ");
  expect(click).toHaveBeenCalledTimes(2);
  expect(submit).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "삭제" }));
  expect(click).toHaveBeenCalledTimes(2);
});

test("icon buttons expose their label, toggle state and keyboard tooltip", async () => {
  const user = userEvent.setup();
  render(
    <TooltipProvider>
      <IconButton label="새 에이전트 작업" icon={<span>+</span>} shortcut={["Ctrl", "N"]} pressed onClick={() => {}} />
    </TooltipProvider>,
  );
  await user.tab();
  expect(screen.getByRole("button", { name: "새 에이전트 작업" })).toHaveAttribute("aria-pressed", "true");
  expect(await screen.findByRole("tooltip")).toHaveTextContent("Ctrl+N");
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("tooltip")).not.toBeInTheDocument();
});

test("disabled icon buttons cannot invoke their action", async () => {
  const user = userEvent.setup();
  const click = vi.fn();
  render(
    <TooltipProvider>
      <IconButton label="삭제" icon={<span>×</span>} disabled onClick={click} />
    </TooltipProvider>,
  );
  const button = screen.getByRole("button", { name: "삭제" });
  expect(button).toBeDisabled();
  await user.click(button);
  expect(click).not.toHaveBeenCalled();
});

test("dialog title and optional description have accessible associations without warnings", () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  const { rerender } = render(
    <Dialog open onOpenChange={() => {}} title="프로젝트" description="프로젝트를 선택하세요">
      <Button>확인</Button>
    </Dialog>,
  );
  expect(screen.getByRole("dialog", { name: "프로젝트" })).toHaveAccessibleDescription("프로젝트를 선택하세요");
  rerender(
    <Dialog open onOpenChange={() => {}} title="프로젝트">
      <Button>확인</Button>
    </Dialog>,
  );
  expect(screen.getByRole("dialog")).not.toHaveAttribute("aria-describedby");
  expect(warn).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
});

test.each(["button", "escape", "backdrop"])(
  "confirm dialog cancels once through %s and restores focus",
  async (dismiss) => {
    const user = userEvent.setup();
    const cancel = vi.fn();
    const confirm = vi.fn();
    function Example() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <Button onClick={() => setOpen(true)}>제거</Button>
          <ConfirmDialog
            open={open}
            title="프로젝트 제거"
            body="목록에서만 지웁니다"
            confirmLabel="프로젝트 제거"
            onConfirm={confirm}
            onCancel={() => {
              cancel();
              setOpen(false);
            }}
          />
        </>
      );
    }
    render(<Example />);
    const trigger = screen.getByRole("button", { name: "제거" });
    await user.click(trigger);
    const cancelButton = screen.getByRole("button", { name: "취소" });
    expect(cancelButton).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole("button", { name: "프로젝트 제거" })).toHaveFocus();
    await user.tab();
    expect(cancelButton).toHaveFocus();
    if (dismiss === "button") await user.click(cancelButton);
    if (dismiss === "escape") await user.keyboard("{Escape}");
    if (dismiss === "backdrop") await user.click(document.querySelector("[data-dialog-overlay]") as Element);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(cancel).toHaveBeenCalledOnce();
    expect(confirm).not.toHaveBeenCalled();
    await waitFor(() => expect(trigger).toHaveFocus());
  },
);

test("Dialog 바닥줄과 제목은 스크롤 본문 밖에 있다", () => {
  render(
    <Dialog
      open
      onOpenChange={() => {}}
      title="프로젝트 명령 실행 승인"
      description="명령을 확인하세요"
      footer={<Button>취소</Button>}
    >
      <p>실행할 명령</p>
    </Dialog>,
  );
  const body = document.querySelector("[data-dialog-body]");
  expect(body).not.toBeNull();
  expect(body).not.toContainElement(screen.getByRole("button", { name: "취소" }));
  expect(body).not.toContainElement(screen.getByRole("heading", { name: "프로젝트 명령 실행 승인" }));
  expect(body).toContainElement(screen.getByText("명령을 확인하세요"));
  expect(body).toContainElement(screen.getByText("실행할 명령"));
  expect(screen.getByRole("dialog")).toContainElement(screen.getByRole("button", { name: "취소" }));
});

test("setUiScale(1.5)는 --ui-zoom을 1.5로 둔다", () => {
  const root = document.documentElement;
  try {
    setUiScale(1.5);
    expect(root.style.zoom).toBe("1.5");
    expect(root.style.getPropertyValue("--ui-zoom")).toBe("1.5");
  } finally {
    root.style.zoom = "";
    root.style.removeProperty("--ui-zoom");
    localStorage.removeItem("devbox.uiScale");
  }
});

test("restoreUiScale은 저장된 배율로 --ui-zoom을 둔다", () => {
  const root = document.documentElement;
  try {
    localStorage.setItem("devbox.uiScale", "1.25");
    restoreUiScale();
    expect(root.style.zoom).toBe("1.25");
    expect(root.style.getPropertyValue("--ui-zoom")).toBe("1.25");
  } finally {
    root.style.zoom = "";
    root.style.removeProperty("--ui-zoom");
    localStorage.removeItem("devbox.uiScale");
  }
});

test("ConfirmDialog는 스크롤 없이 취소에 포커스를 준다", () => {
  const focus = vi.spyOn(HTMLElement.prototype, "focus");
  render(
    <ConfirmDialog
      open
      title="프로젝트 제거"
      body="목록에서만 지웁니다"
      confirmLabel="프로젝트 제거"
      onConfirm={() => {}}
      onCancel={() => {}}
    />,
  );
  const cancel = screen.getByRole("button", { name: "취소" });
  expect(cancel).toHaveFocus();
  // Radix calls focus({ preventScroll: true }) itself, so only calls on [취소] count.
  expect(focus.mock.calls.filter((_, index) => focus.mock.contexts[index] === cancel)).toEqual([
    [{ preventScroll: true }],
  ]);
});

test("ConfirmDialog 본문의 줄바꿈은 설명에서 줄로 남는다", () => {
  render(
    <ConfirmDialog
      open
      title="PR 만들기"
      body={"기준 main · 브랜치 fix\nPR 제목: 고침"}
      confirmLabel="PR 만들기"
      tone="primary"
      onConfirm={() => {}}
      onCancel={() => {}}
    />,
  );
  const description = document.getElementById(screen.getByRole("dialog").getAttribute("aria-describedby") ?? "");
  expect(description?.textContent).toBe("기준 main · 브랜치 fix\nPR 제목: 고침");
  expect(description).toHaveClass(dialogStyles.description as string);
  // Vitest does not load CSS here, so check the rule the class carries in the source.
  const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "Dialog.module.css"), "utf8");
  expect(css).toMatch(/\.description\s*\{[^}]*white-space:\s*pre-line;/);
});

test("confirm invokes only the named action", async () => {
  const user = userEvent.setup();
  const confirm = vi.fn();
  const cancel = vi.fn();
  render(
    <ConfirmDialog
      open
      title="프로젝트 제거"
      body="목록에서만 지웁니다"
      confirmLabel="프로젝트 제거"
      onConfirm={confirm}
      onCancel={cancel}
    />,
  );
  await user.click(screen.getByRole("button", { name: "프로젝트 제거" }));
  expect(confirm).toHaveBeenCalledOnce();
  expect(cancel).not.toHaveBeenCalled();
});

test("diagnostic copy is optional and announces success", async () => {
  const user = userEvent.setup();
  const write = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  const { rerender } = render(<ErrorState title="저장하지 못했습니다" />);
  expect(screen.queryByRole("button", { name: "진단 복사" })).not.toBeInTheDocument();
  rerender(<ErrorState title="저장하지 못했습니다" diagnosticId="ab12cd34" />);
  await user.click(screen.getByRole("button", { name: "진단 복사" }));
  expect(write).toHaveBeenCalledWith("devbox 진단 ID: ab12cd34");
  expect(screen.getByRole("status")).toHaveTextContent("진단 ID를 복사했습니다");
});

test.each(["rejected", "unavailable"])(
  "diagnostic copy handles %s clipboard without an unhandled rejection",
  async (mode) => {
    const user = userEvent.setup();
    if (mode === "rejected") vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error("denied"));
    else Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
    render(<ErrorState title="저장하지 못했습니다" diagnosticId="ab12cd34" />);
    await user.click(screen.getByRole("button", { name: "진단 복사" }));
    expect(screen.getByRole("status")).toHaveTextContent("복사하지 못했습니다");
    expect(screen.getByText("ab12cd34")).toBeVisible();
  },
);

test("status indicators distinguish every tone by shape and expose names", () => {
  const tones = ["ok", "warn", "danger", "progress", "idle"] as const;
  render(
    <>
      {tones.map((tone) => (
        <StatusDot key={tone} tone={tone} label={tone} />
      ))}
    </>,
  );
  expect(tones.map((tone) => screen.getByRole("img", { name: tone }).getAttribute("data-shape"))).toEqual([
    "circle",
    "triangle",
    "square",
    "diamond",
    "ring",
  ]);
});

test("banners, empty states and shortcut hints preserve content and actions", async () => {
  const user = userEvent.setup();
  const retry = vi.fn();
  render(
    <>
      <Banner tone="danger" actions={<Button onClick={retry}>다시 시도</Button>}>
        연결이 끊겼습니다
      </Banner>
      <EmptyState title="프로젝트가 없습니다" body="프로젝트를 추가하세요" action={<Button>프로젝트 추가</Button>} />
      <Kbd keys={["Ctrl", "K"]} />
    </>,
  );
  expect(screen.getByRole("alert")).toHaveTextContent("연결이 끊겼습니다");
  expect(screen.getByText("프로젝트를 추가하세요")).toBeVisible();
  expect(screen.getByText("Ctrl+K")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "다시 시도" }));
  expect(retry).toHaveBeenCalledOnce();
});

test("Dialog supports onCloseAutoFocus override, conditional unmount focus restore, and does not steal focus from new targets", async () => {
  const user = userEvent.setup();
  const custom = vi.fn((event: Event) => event.preventDefault());
  function ConditionalExample() {
    const [show, setShow] = useState(false);
    const [second, setSecond] = useState(false);
    return (
      <>
        <Button onClick={() => setShow(true)}>조건부 열기</Button>
        <Button onClick={() => setSecond(true)}>다른 열기</Button>
        {show && (
          <Dialog open onOpenChange={() => setShow(false)} title="조건부 창">
            <Button onClick={() => setShow(false)}>닫기</Button>
            <Button
              onClick={() => {
                setShow(false);
                setSecond(true);
              }}
            >
              다음 창 열기
            </Button>
          </Dialog>
        )}
        <Dialog open={second} onOpenChange={setSecond} title="두 번째 창" onCloseAutoFocus={custom}>
          <Button onClick={() => setSecond(false)}>완료</Button>
        </Dialog>
      </>
    );
  }
  render(<ConditionalExample />);
  const trigger = screen.getByRole("button", { name: "조건부 열기" });
  await user.click(trigger);
  await user.click(screen.getByRole("button", { name: "닫기" }));
  await waitFor(() => expect(trigger).toHaveFocus());

  await user.click(trigger);
  await user.click(screen.getByRole("button", { name: "다음 창 열기" }));
  const doneButton = await screen.findByRole("button", { name: "완료" });
  await waitFor(() => expect(doneButton).toHaveFocus());
  await user.click(doneButton);
  expect(custom).toHaveBeenCalledOnce();
  expect(trigger).not.toHaveFocus();
});

test("Dialog preserves focus restore under StrictMode and respects custom onCloseAutoFocus on conditional unmount", async () => {
  const user = userEvent.setup();
  const custom = vi.fn((event: Event) => {
    event.preventDefault();
  });
  function StrictExample() {
    const [show, setShow] = useState(false);
    const [showCustom, setShowCustom] = useState(false);
    return (
      <StrictMode>
        <Button onClick={() => setShow(true)}>StrictMode 열기</Button>
        <Button onClick={() => setShowCustom(true)}>커스텀 닫기 열기</Button>
        {show && (
          <Dialog open onOpenChange={() => setShow(false)} title="StrictMode 창">
            <Button onClick={() => setShow(false)}>닫기</Button>
          </Dialog>
        )}
        {showCustom && (
          <Dialog open onOpenChange={() => setShowCustom(false)} title="커스텀 창" onCloseAutoFocus={custom}>
            <Button onClick={() => setShowCustom(false)}>커스텀 닫기</Button>
          </Dialog>
        )}
      </StrictMode>
    );
  }
  render(<StrictExample />);
  const strictTrigger = screen.getByRole("button", { name: "StrictMode 열기" });
  await user.click(strictTrigger);
  await user.click(screen.getByRole("button", { name: "닫기" }));
  await waitFor(() => expect(strictTrigger).toHaveFocus());

  const customTrigger = screen.getByRole("button", { name: "커스텀 닫기 열기" });
  await user.click(customTrigger);
  await user.click(screen.getByRole("button", { name: "커스텀 닫기" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  expect(customTrigger).not.toHaveFocus();
});

test("design tokens meet WCAG AA contrast and define the z-index scale without undefined CSS vars", () => {
  const uiDir = dirname(fileURLToPath(import.meta.url));
  const srcDir = join(uiDir, "..");
  const tokens = readFileSync(join(uiDir, "tokens.css"), "utf8");
  for (const z of ["--z-panel:", "--z-dialog:", "--z-popover:", "--z-toast:", "--z-tooltip:"]) {
    expect(tokens).toContain(z);
  }
  const parseHex = (h: string): [number, number, number] => {
    const n = Number.parseInt(h.slice(1), 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  };
  const lum = (rgb: [number, number, number]) => {
    const [r, g, b] = rgb.map((v) => {
      const c = v / 255;
      return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  };
  const ratio = (a: string, b: string) => {
    const [hi, lo] = [lum(parseHex(a)), lum(parseHex(b))].sort((x, y) => y - x);
    return (hi! + 0.05) / (lo! + 0.05);
  };
  const block = (marker: string) => {
    const start = tokens.indexOf(marker);
    const open = tokens.indexOf("{", start);
    const close = tokens.indexOf("}", open);
    const map: Record<string, string> = {};
    for (const m of tokens.slice(open, close).matchAll(/(--[a-z0-9-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) {
      map[m[1]!] = m[2]!;
    }
    return map;
  };
  for (const [name, vars] of [
    ["dark", block('[data-theme="dark"]')],
    ["light", block('[data-theme="light"]')],
  ] as const) {
    for (const fg of ["--fg", "--fg-muted", "--fg-subtle", "--accent", "--ok", "--warn", "--danger", "--info"]) {
      for (const bg of ["--bg-0", "--bg-1", "--bg-2", "--bg-3", "--surface"]) {
        expect(ratio(vars[fg]!, vars[bg]!), `${name} ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
      }
    }
    expect(ratio(vars["--accent-fg"]!, vars["--accent"]!), `${name} --accent-fg on --accent`).toBeGreaterThanOrEqual(
      4.5,
    );
  }
  expect(readFileSync(join(srcDir, "features/source/deps/deps.module.css"), "utf8")).not.toContain("var(--bg)");
  expect(readFileSync(join(srcDir, "features/source/source.module.css"), "utf8")).not.toContain("var(--shadow-md)");
  expect(readFileSync(join(srcDir, "features/tools/transforms/Transforms.module.css"), "utf8")).not.toContain(
    "var(--success",
  );
  expect(readFileSync(join(uiDir, "Dialog.module.css"), "utf8")).toContain("z-index: var(--z-dialog)");
  expect(readFileSync(join(uiDir, "Tooltip.tsx"), "utf8")).not.toContain("style={{");
  expect(readFileSync(join(uiDir, "Tooltip.module.css"), "utf8")).toContain("z-index: var(--z-tooltip)");
  for (const rel of [
    "features/capture/CaptureWindow.tsx",
    "features/notes/notes.module.css",
    "features/source/source.module.css",
    "features/terminal/TerminalPage.module.css",
  ]) {
    expect(readFileSync(join(srcDir, rel), "utf8"), rel).not.toMatch(/100d?vh/);
  }
  for (const rel of [
    "features/notifications/NotificationCenter.module.css",
    "ui/Toast.module.css",
    "shell/CommandPalette.module.css",
    "shell/GateDetails.tsx",
    "shell/StartupProblems.tsx",
    "features/tools/transforms/Transforms.module.css",
    "features/terminal/SessionFolderDialog.tsx",
  ]) {
    expect(readFileSync(join(srcDir, rel), "utf8"), rel).toContain("var(--ui-zoom, 1)");
  }
});

test("a menu opened at a point stands there, divided by the UI scale, and gives the focus back", async () => {
  const user = userEvent.setup();
  const select = vi.fn();
  function Host() {
    const [open, setOpen] = useState(false);
    const host = useRef<HTMLButtonElement>(null);
    return (
      <>
        <button ref={host} type="button" onClick={() => setOpen(true)}>
          연 곳
        </button>
        <Menu
          open={open}
          onOpenChange={setOpen}
          at={{ x: 300, y: 150 }}
          onCloseFocus={() => host.current?.focus()}
          items={[{ label: "고르기", onSelect: select }]}
        />
      </>
    );
  }
  const root = document.documentElement;
  try {
    setUiScale(1.5);
    render(<Host />);
    await user.click(screen.getByRole("button", { name: "연 곳" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(document.querySelector("[data-menu-point]")).toHaveStyle({ left: "200px", top: "100px" });
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.getByRole("button", { name: "연 곳" })).toHaveFocus());
    expect(select).not.toHaveBeenCalled();
  } finally {
    root.style.zoom = "";
    root.style.removeProperty("--ui-zoom");
    localStorage.removeItem("devbox.uiScale");
  }
});

test("a tooltip without content opens nothing later, and leaves the delay of the next one", () => {
  vi.useFakeTimers();
  const wait = (ms: number) => act(() => void vi.advanceTimersByTime(ms));
  const view = (content?: string) => (
    <TooltipProvider>
      <Tooltip content={content}>
        <button type="button">탭</button>
      </Tooltip>
      <Tooltip content="새 탭 만들기">
        <button type="button">더하기</button>
      </Tooltip>
    </TooltipProvider>
  );
  try {
    const { rerender } = render(view());
    const tab = screen.getByRole("button", { name: "탭" });
    const hover = () => fireEvent.pointerMove(tab, { pointerType: "mouse" });
    hover();
    wait(1000);
    fireEvent.pointerLeave(tab);
    fireEvent.pointerMove(screen.getByRole("button", { name: "더하기" }), { pointerType: "mouse" });
    wait(100);
    expect(screen.queryByRole("tooltip")).toBeNull();
    fireEvent.pointerLeave(screen.getByRole("button", { name: "더하기" }));
    wait(1000);
    hover();
    wait(1000);
    act(() => tab.focus());
    rerender(view("고정한 탭"));
    wait(1000);
    expect(screen.queryByRole("tooltip")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("a tooltip whose content goes while it is open does not come back with the content", async () => {
  const view = (content?: string) => (
    <TooltipProvider>
      <Tooltip content={content}>
        <button type="button">탭</button>
      </Tooltip>
    </TooltipProvider>
  );
  const { rerender } = render(view("고정한 탭"));
  const tab = screen.getByRole("button", { name: "탭" });
  act(() => tab.focus());
  expect(screen.getByRole("tooltip")).toBeInTheDocument();
  rerender(view());
  act(() => tab.blur());
  rerender(view("고정한 탭"));
  expect(screen.queryByRole("tooltip")).toBeNull();
});

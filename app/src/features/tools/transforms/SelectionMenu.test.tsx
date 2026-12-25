import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { SelectionMenu } from "./SelectionMenu";

it("keeps composition in the editor and the captured text on the second item", async () => {
  const send = vi.fn();
  const quote = vi.fn();
  render(
    <SelectionMenu
      label="선택 영역"
      getSelection={() => "글"}
      items={[
        { label: "변환 도구로 보내기", onSelect: send },
        { label: "대화에 인용", onSelect: quote },
      ]}
    >
      <textarea />
    </SelectionMenu>,
  );
  const box = screen.getByRole("textbox");
  box.focus();
  fireEvent.compositionStart(box);
  fireEvent.keyDown(box, { key: "ContextMenu", isComposing: true });
  fireEvent.contextMenu(box);
  expect(box).toHaveFocus();
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.compositionEnd(box);
  fireEvent.keyDown(box, { key: "ContextMenu" });
  await userEvent.keyboard("{ArrowDown}{Enter}");
  expect(quote).toHaveBeenCalledWith("글");
  expect(send).not.toHaveBeenCalled();
  expect(box).toHaveFocus();
});

it("opens by Shift+F10, focuses the action, sends the captured selection and closes", async () => {
  const send = vi.fn();
  const get = vi.fn(() => "selected");
  render(
    <SelectionMenu label="선택 영역" getSelection={get} items={[{ label: "변환 도구로 보내기", onSelect: send }]}>
      <span>content</span>
    </SelectionMenu>,
  );
  const host = screen.getByRole("group", { name: "선택 영역" });
  host.focus();
  fireEvent.keyDown(host, { key: "F10", shiftKey: true });
  expect(screen.getByRole("menuitem")).toHaveFocus();
  get.mockReturnValue("");
  await userEvent.keyboard("{Enter}");
  expect(send).toHaveBeenCalledWith("selected");
  expect(screen.queryByRole("menu")).not.toBeInTheDocument();
});
it("supports ContextMenu and Escape with focus restored, and ignores empty selections", () => {
  const get = vi.fn(() => "selected");
  render(
    <SelectionMenu label="선택 영역" getSelection={get} items={[{ label: "변환 도구로 보내기", onSelect: vi.fn() }]}>
      <span>content</span>
    </SelectionMenu>,
  );
  const host = screen.getByRole("group");
  host.focus();
  fireEvent.keyDown(host, { key: "ContextMenu" });
  fireEvent.keyDown(screen.getByRole("menuitem"), { key: "Escape" });
  expect(host).toHaveFocus();
  expect(screen.queryByRole("menu")).toBeNull();
  get.mockReturnValue("");
  fireEvent.contextMenu(host);
  expect(screen.queryByRole("menu")).toBeNull();
});
it("dismisses on outside pointer input", () => {
  render(
    <SelectionMenu
      label="선택 영역"
      getSelection={() => "selected"}
      items={[{ label: "변환 도구로 보내기", onSelect: vi.fn() }]}
    >
      <span>content</span>
    </SelectionMenu>,
  );
  fireEvent.contextMenu(screen.getByRole("group"));
  fireEvent.pointerDown(document.body);
  expect(screen.queryByRole("menu")).toBeNull();
});
it("scales menu coordinates and viewport bounds by root UI zoom", () => {
  const prevZoom = document.documentElement.style.zoom;
  const prevWidth = window.innerWidth;
  const prevHeight = window.innerHeight;
  try {
    document.documentElement.style.zoom = "1.5";
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 1200 });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: 900 });
    render(
      <SelectionMenu
        label="선택 영역"
        getSelection={() => "selected"}
        items={[{ label: "변환 도구로 보내기", onSelect: vi.fn() }]}
      >
        <span>content</span>
      </SelectionMenu>,
    );
    fireEvent.contextMenu(screen.getByRole("group"), { clientX: 600, clientY: 450 });
    const menu = screen.getByRole("menu");
    expect(menu.style.left).toBe("400px");
    expect(menu.style.top).toBe("300px");
    // Near the bottom-right edge, clamp inside zoomed viewport (1200/1.5 - 220 = 580, 900/1.5 - 48 = 552).
    fireEvent.contextMenu(screen.getByRole("group"), { clientX: 1180, clientY: 890 });
    expect(screen.getByRole("menu").style.left).toBe("580px");
    expect(screen.getByRole("menu").style.top).toBe("552px");
  } finally {
    document.documentElement.style.zoom = prevZoom;
    Object.defineProperty(window, "innerWidth", { configurable: true, value: prevWidth });
    Object.defineProperty(window, "innerHeight", { configurable: true, value: prevHeight });
  }
});
it("moves through several items with the arrows and keeps them inside the window", async () => {
  const chosen = vi.fn();
  render(
    <SelectionMenu
      label="선택 영역"
      getSelection={() => "selected"}
      items={["첫째", "둘째", "셋째"].map((label) => ({ label, onSelect: () => chosen(label) }))}
    >
      <span>content</span>
    </SelectionMenu>,
  );
  fireEvent.contextMenu(screen.getByRole("group"), { clientX: 10, clientY: 5000 });
  expect(screen.getByRole("menu").style.top).toBe(`${window.innerHeight - 8 - 3 * 40}px`);
  const item = (name: string) => screen.getByRole("menuitem", { name });
  expect(item("첫째")).toHaveFocus();
  await userEvent.keyboard("{ArrowUp}");
  expect(item("셋째")).toHaveFocus();
  await userEvent.keyboard("{ArrowDown}");
  expect(item("첫째")).toHaveFocus();
  await userEvent.keyboard("{ArrowDown}");
  expect(item("둘째")).toHaveFocus();
  await userEvent.keyboard("{End}");
  expect(item("셋째")).toHaveFocus();
  await userEvent.keyboard("{Home}{ArrowDown}{Enter}");
  expect(chosen).toHaveBeenCalledWith("둘째");
});

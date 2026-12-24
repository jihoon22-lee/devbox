import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { GeneralSettings } from "./GeneralSettings";
import { restorePreferences, setEnterSends, setTerminalFont, setUiScale, usePreferences } from "./preferences";

test("turning off project restoration forgets only the new workspace metadata", () => {
  localStorage.setItem("devbox.workspace.v1.panels.a", "{}");
  localStorage.setItem("devbox.workspace.v1.panels.b", "{}");
  localStorage.setItem("devbox.workspace.v1.files.a", "{}");
  localStorage.setItem("devbox.workspace.v1.run.b", "{}");
  localStorage.setItem("devbox.source.recent", "[]");
  localStorage.setItem("devbox.terminalLayout", "existing");
  render(<GeneralSettings />);
  const remember = screen.getByRole("checkbox", { name: "프로젝트별 작업 환경 기억" });
  expect(remember).toBeChecked();
  fireEvent.click(remember);
  expect(remember).not.toBeChecked();
  expect(localStorage.getItem("devbox.workspace.v1.panels.a")).toBeNull();
  expect(localStorage.getItem("devbox.workspace.v1.panels.b")).toBeNull();
  expect(localStorage.getItem("devbox.workspace.v1.files.a")).toBeNull();
  expect(localStorage.getItem("devbox.workspace.v1.run.b")).toBeNull();
  expect(localStorage.getItem("devbox.source.recent")).toBe("[]");
  expect(localStorage.getItem("devbox.terminalLayout")).toBe("existing");
  fireEvent.click(remember);
});

test("general settings apply and persist bounded appearance preferences", () => {
  render(<GeneralSettings />);
  fireEvent.change(screen.getByLabelText("테마"), { target: { value: "light" } });
  expect(document.documentElement.dataset.theme).toBe("light");
  fireEvent.change(screen.getByLabelText("UI 배율 (%)"), { target: { value: "150" } });
  fireEvent.blur(screen.getByLabelText("UI 배율 (%)"));
  expect(document.documentElement.style.zoom).toBe("1.5");
  fireEvent.change(screen.getByLabelText("터미널 글꼴 크기"), { target: { value: "18" } });
  fireEvent.blur(screen.getByLabelText("터미널 글꼴 크기"));
  expect(localStorage.getItem("devbox.terminalFont")).toBe("18");
});

beforeEach(() => {
  setTerminalFont(13);
  setUiScale(1);
});
test("font numeric editing accepts clear then type 20 on blur", async () => {
  render(<GeneralSettings />);
  const input = screen.getByLabelText("터미널 글꼴 크기");
  await userEvent.clear(input);
  await userEvent.type(input, "20");
  await userEvent.tab();
  expect(input).toHaveValue(20);
  expect(localStorage.getItem("devbox.terminalFont")).toBe("20");
});
test("scale numeric editing accepts clear then type 125 on blur", async () => {
  render(<GeneralSettings />);
  const input = screen.getByLabelText("UI 배율 (%)");
  await userEvent.clear(input);
  await userEvent.type(input, "125");
  await userEvent.tab();
  expect(input).toHaveValue(125);
  expect(document.documentElement.style.zoom).toBe("1.25");
});

test("numeric drafts keep the current value for empty or invalid input and clamp only on commit", async () => {
  render(<GeneralSettings />);
  const font = screen.getByLabelText("터미널 글꼴 크기");
  await userEvent.clear(font);
  expect(localStorage.getItem("devbox.terminalFont")).toBe("13");
  await userEvent.tab();
  expect(font).toHaveValue(13);
  fireEvent.change(font, { target: { value: "invalid" } });
  fireEvent.blur(font);
  expect(font).toHaveValue(13);
  await userEvent.clear(font);
  await userEvent.type(font, "200");
  expect(font).toHaveValue(200);
  expect(localStorage.getItem("devbox.terminalFont")).toBe("13");
  await userEvent.keyboard("{Enter}");
  expect(font).toHaveValue(28);
  const scale = screen.getByLabelText("UI 배율 (%)");
  await userEvent.clear(scale);
  await userEvent.type(scale, "80");
  expect(document.documentElement.style.zoom).toBe("1");
  await userEvent.tab();
  expect(scale).toHaveValue(90);
  expect(document.documentElement.style.zoom).toBe("0.9");
});
test("external preferences changes replace displayed numeric drafts", async () => {
  render(<GeneralSettings />);
  const font = screen.getByLabelText("터미널 글꼴 크기");
  const scale = screen.getByLabelText("UI 배율 (%)");
  await userEvent.clear(font);
  await userEvent.type(font, "20");
  act(() => setTerminalFont(17, false));
  expect(font).toHaveValue(17);
  await userEvent.clear(scale);
  await userEvent.type(scale, "125");
  act(() => setUiScale(1.4));
  expect(scale).toHaveValue(140);
  await userEvent.tab();
  expect(document.documentElement.style.zoom).toBe("1.4");
});

test("a number left by another tab is applied, and an emptied one keeps the old value", () => {
  const first = render(<GeneralSettings />);
  fireEvent.change(screen.getByLabelText("터미널 글꼴 크기"), { target: { value: "16" } });
  expect(localStorage.getItem("devbox.terminalFont")).toBe("13");
  // React calls no onBlur for a field that is taken off the screen.
  first.unmount();
  expect(localStorage.getItem("devbox.terminalFont")).toBe("16");
  const second = render(<GeneralSettings />);
  fireEvent.change(screen.getByLabelText("터미널 글꼴 크기"), { target: { value: "" } });
  second.unmount();
  expect(localStorage.getItem("devbox.terminalFont")).toBe("16");
});

test("Enter sends is off at first, and its checkbox changes the stored value with the preference", () => {
  render(<GeneralSettings />);
  const box = screen.getByRole("checkbox", { name: "Enter로 보내기" });
  expect(box).not.toBeChecked();
  expect(box).toHaveAccessibleDescription(
    "켜면 에이전트에게 쓰는 지시를 Enter로 보내고 Shift+Enter로 줄을 바꿉니다. Ctrl+Enter는 언제나 보냅니다. 한글을 조합하는 중의 Enter는 글자만 확정합니다. 노트와 터미널의 키는 그대로입니다.",
  );
  fireEvent.click(box);
  expect(localStorage.getItem("devbox.enterSends")).toBe("true");
  expect(usePreferences.getState().enterSends).toBe(true);
  fireEvent.click(box);
  expect(localStorage.getItem("devbox.enterSends")).toBe("false");
  expect(usePreferences.getState().enterSends).toBe(false);
});

test("only the stored value true turns Enter sends on", () => {
  const stop = restorePreferences();
  onTestFinished(() => {
    stop();
    setEnterSends(false);
  });
  for (const [stored, on] of [
    ["1", false],
    ["true", true],
    ["TRUE", false],
  ] as const) {
    localStorage.setItem("devbox.enterSends", stored);
    window.dispatchEvent(new StorageEvent("storage", { key: "devbox.enterSends" }));
    expect(usePreferences.getState().enterSends).toBe(on);
  }
});

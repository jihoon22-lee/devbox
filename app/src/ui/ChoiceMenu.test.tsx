import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type Choice, ChoiceMenu } from "./ChoiceMenu";

afterEach(cleanup);

const CHOICES: Choice[] = [
  { value: null, label: "도구 설정대로" },
  { value: "ask", label: "실행 전에 묻기", note: "명령마다 먼저 묻습니다" },
  { value: "all", label: "모두 허용", mark: "다시 열어 적용" },
];

function mount(choices = CHOICES, value: string | null = "ask", message?: string) {
  const user = userEvent.setup();
  const choose = vi.fn();
  render(
    <ChoiceMenu
      trigger={<button type="button">권한: 실행 전에 묻기</button>}
      label="권한"
      choices={choices}
      value={value}
      onChoose={choose}
      message={message}
    />,
  );
  const trigger = screen.getByRole("button");
  const item = (name: string) => screen.getByRole("menuitemradio", { name });
  const open = async () => {
    trigger.focus();
    await user.keyboard("{Enter}");
  };
  return { user, choose, trigger, item, open };
}

test("Enter goes to the first item, and the arrows and Enter choose", async () => {
  const { user, choose, trigger, item, open } = mount();
  await open();
  expect(screen.getByRole("menu", { name: "권한" })).toBeInTheDocument();
  expect(item("도구 설정대로")).toHaveFocus();
  await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  expect(choose.mock.calls).toEqual([["all"]]);
  expect(screen.queryByRole("menu")).toBeNull();
  expect(trigger).toHaveFocus();
});

test("the tool's own setting is chosen as nothing", async () => {
  const { user, choose, open } = mount();
  await open();
  await user.keyboard("{Enter}");
  expect(choose.mock.calls).toEqual([[null]]);
});

test("the chosen one is marked, a note is read as its description and a mark with its name", async () => {
  const { item, open } = mount();
  await open();
  expect(item("실행 전에 묻기")).toHaveAttribute("aria-checked", "true");
  expect(item("실행 전에 묻기")).toHaveAccessibleDescription("명령마다 먼저 묻습니다");
  expect(item("도구 설정대로")).toHaveAttribute("aria-checked", "false");
  expect(item("모두 허용 다시 열어 적용")).toBeInTheDocument();
  expect(screen.getByRole("menu")).not.toHaveAttribute("aria-describedby");
});

test("the chosen one pressed again chooses nothing", async () => {
  const { user, choose, item, open } = mount();
  await open();
  await user.click(item("실행 전에 묻기"));
  expect(screen.queryByRole("menu")).toBeNull();
  expect(choose).not.toHaveBeenCalled();
});

test("with nothing to choose the message is what is read", async () => {
  const { user, trigger, open } = mount([], null, "이 도구에서는 모델을 바꿀 수 없습니다.");
  await open();
  expect(screen.getByRole("menu", { name: "권한" })).toHaveAccessibleDescription(
    "이 도구에서는 모델을 바꿀 수 없습니다.",
  );
  expect(screen.queryByRole("menuitemradio")).toBeNull();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(trigger).toHaveFocus();
});

test("a key that is held neither chooses nor opens the list again", async () => {
  const { user, choose, trigger, item, open } = mount();
  await open();
  fireEvent.keyDown(item("도구 설정대로"), { key: "Enter", repeat: true });
  expect(choose).not.toHaveBeenCalled();
  await user.keyboard("{Escape}");
  expect(trigger).toHaveFocus();
  // Not cancelled, the browser would press the button.
  expect(fireEvent.keyDown(trigger, { key: "Enter", repeat: true })).toBe(false);
  expect(screen.queryByRole("menu")).toBeNull();
});

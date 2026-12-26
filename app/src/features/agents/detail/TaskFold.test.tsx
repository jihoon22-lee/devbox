import { act, fireEvent, render, screen } from "@testing-library/react";
import { Button } from "../../../ui";
import { TaskFold, UnfoldButton, useTaskFold } from "./TaskFold";

function Screen() {
  const fold = useTaskFold();
  return (
    <>
      <TaskFold fold={fold}>
        <Button disabled>못 누르는 단추</Button>
        <Button>제목 고치기</Button>
        <Button>더 보기</Button>
      </TaskFold>
      <UnfoldButton fold={fold} />
    </>
  );
}
const button = (name: string) => screen.getByRole("button", { name });

/** What the browser does with the focus in `element` once the height of the pane no longer draws it. */
function hide(element: HTMLElement) {
  element.checkVisibility = () => false;
  act(() => element.blur());
}

test("the focus goes on when the height of the pane hides what has it", () => {
  render(<Screen />);
  act(() => button("더 보기").focus());
  hide(button("더 보기"));
  expect(button("작업 정보")).toHaveFocus();
  hide(button("작업 정보"));
  expect(button("제목 고치기")).toHaveFocus();
});

test("a focus that leaves what is still drawn is left alone", () => {
  render(<Screen />);
  for (const name of ["더 보기", "작업 정보"]) {
    act(() => button(name).focus());
    button(name).checkVisibility = () => true;
    act(() => button(name).blur());
    expect(document.body).toHaveFocus();
  }
  // Nor is it taken from where it went.
  act(() => button("더 보기").focus());
  button("더 보기").checkVisibility = () => false;
  fireEvent.focusOut(button("더 보기"), { relatedTarget: button("제목 고치기") });
  expect(button("작업 정보")).not.toHaveFocus();
});

test("task notices share one scroll region above the conversation", () => {
  render(<Screen />);
  const region = screen.getByRole("region", { name: "작업 정보와 알림" });
  expect(button("작업 정보")).toHaveAttribute("aria-controls", region.id);
  expect(region).toContainElement(button("더 보기"));
  fireEvent.click(button("작업 정보"));
  expect(region).toHaveAttribute("data-open");
});

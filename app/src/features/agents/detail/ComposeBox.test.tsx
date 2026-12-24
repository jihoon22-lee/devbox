import { fireEvent, render, screen } from "@testing-library/react";
import { ComposeBox } from "./ComposeBox";
import { composingDrafts } from "./drafts";

test("the box says while its draft is being composed, also when it goes away in between", () => {
  const view = render(
    <ComposeBox draftId="a" placeholder="" onSubmit={() => {}}>
      {null}
    </ComposeBox>,
  );
  const box = screen.getByLabelText("에이전트에게 보낼 지시");
  fireEvent.compositionStart(box);
  expect(composingDrafts.has("a")).toBe(true);
  fireEvent.compositionEnd(box);
  expect(composingDrafts.has("a")).toBe(false);
  fireEvent.compositionStart(box);
  view.unmount();
  expect(composingDrafts.has("a")).toBe(false);
});

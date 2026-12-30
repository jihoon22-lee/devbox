import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { Dialog } from "../../../ui";
import { holdUser } from "./holdUser";

afterEach(cleanup);

test("a move dialog can restore focus to the app until the shell opens", async () => {
  const shell = (
    <main tabIndex={-1}>
      <input aria-label="다른 입력" />
    </main>
  );
  const page = (show: boolean) => (
    <>
      {shell}
      {show && (
        <Dialog open title="터미널로 옮기기" onOpenChange={() => {}}>
          <button type="button">옮기기</button>
        </Dialog>
      )}
    </>
  );
  const view = render(page(true));
  const button = screen.getByRole("button", { name: "옮기기" });
  button.focus();
  const allowed = holdUser(undefined);
  view.rerender(page(false));
  await waitFor(() => expect(screen.getByRole("main")).toHaveFocus());
  expect(allowed()).toBe(true);
  screen.getByLabelText("다른 입력").focus();
  expect(allowed()).toBe(false);
});

test("a move to main from a regular field is not a dialog restoration", () => {
  render(
    <main tabIndex={-1}>
      <input aria-label="활성 입력" />
    </main>,
  );
  screen.getByLabelText("활성 입력").focus();
  const allowed = holdUser(undefined);
  screen.getByRole("main").focus();
  expect(allowed()).toBe(false);
});

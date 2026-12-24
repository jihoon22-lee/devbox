import { act, render, screen } from "@testing-library/react";
import { showFocused } from "./showFocused";

test("a button that gets the focus is brought into sight, a row that is clicked is not", () => {
  const seen = vi.fn();
  Object.assign(Element.prototype, { scrollIntoView: seen });
  render(
    <ul onFocus={showFocused}>
      <li tabIndex={-1}>
        <button type="button">단추</button>
      </li>
    </ul>,
  );
  act(() => screen.getByRole("listitem").focus());
  expect(seen).not.toHaveBeenCalled();
  act(() => screen.getByRole("button").focus());
  expect(seen.mock.contexts).toEqual([screen.getByRole("button")]);
  expect(seen).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
});

import { render, screen } from "@testing-library/react";
import { DiffView } from "./DiffView";
import { parseUnifiedDiff } from "./diff";

const file = parseUnifiedDiff("diff --git a/x b/x\n@@ -1,2 +1,2 @@\n-one\n+ONE\n two\n")[0]!;

test("without a way to select lines their numbers are text", () => {
  const view = render(<DiffView file={file} />);
  expect(screen.queryAllByRole("button")).toHaveLength(0);
  const lines = [...view.container.querySelectorAll("[data-kind]")].map((line) => line.textContent);
  expect(lines).toEqual(["1−one", "1+ONE", "22 two"]);
});

test("long lines are broken when asked to", () => {
  const view = render(<DiffView file={file} wrap />);
  expect(view.container.firstElementChild?.className).toMatch(/wrap/);
  view.rerender(<DiffView file={file} />);
  expect(view.container.firstElementChild?.className).not.toMatch(/wrap/);
});

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import type { CellValue, Field } from "../../../rpc/gen/rpc";
import { CellEditor } from "./CellEditor";

afterEach(cleanup);
const options = [
  { value: "todo", name: "할 일" },
  { value: "done", name: "완료" },
];
function begin(type: Field["type"] = "text", value: CellValue | null = null) {
  const save = vi.fn(),
    cancel = vi.fn(),
    invalid = vi.fn();
  const field = { type, key: "item", name: "항목", options };
  const result = render(
    <StrictMode>
      <CellEditor
        field={field}
        cell={{ value, issue: null }}
        label="항목"
        onSave={save}
        onInvalid={invalid}
        onCancel={cancel}
      />
    </StrictMode>,
  );
  return { ...result, save, cancel, invalid };
}
const box = () => screen.getByLabelText("항목");
const type = (value: string) => fireEvent.change(box(), { target: { value } });
const key = (key: string, shiftKey = false) => fireEvent.keyDown(document.activeElement!, { key, code: key, shiftKey });
test.each(["swallowed", "passes", "after"])(
  "a composing Enter (%s) saves once on the first ordinary press",
  (order) => {
    const { save, cancel } = begin();
    const input = box();
    fireEvent.compositionStart(input);
    type("완료");
    if (order !== "after") fireEvent.keyDown(input, { key: "Process", code: "Enter", keyCode: 229 });
    fireEvent.compositionEnd(input);
    if (order !== "swallowed") key("Enter");
    fireEvent.keyUp(input, { code: "Enter" });
    expect(save).toHaveBeenCalledTimes(order === "after" ? 1 : 0);
    expect(cancel).not.toHaveBeenCalled();
    key("Enter");
    fireEvent.blur(input);
    expect(save).toHaveBeenCalledExactlyOnceWith("완료", "stay");
  },
);
test.each(["", "12", "12a"])("unmount with %s commits at most once, including StrictMode", (value) => {
  const { save, invalid, cancel, unmount } = begin("number");
  expect(save).not.toHaveBeenCalled();
  if (value) type(value);
  unmount();
  expect(cancel).not.toHaveBeenCalled();
  expect(save).toHaveBeenCalledTimes(value === "12" ? 1 : 0);
  expect(invalid).toHaveBeenCalledTimes(value === "12a" ? 1 : 0);
  if (value === "12a") expect(invalid).toHaveBeenCalledWith(value);
});
test.each(["text", "url", "number", "date"] as const)("%s clears, confirms, tabs and cancels", (kind) => {
  const initial = kind === "date" ? "2026-12-30" : "12";
  let editor = begin(kind, initial);
  type("");
  key("Tab", true);
  expect(editor.save).toHaveBeenCalledExactlyOnceWith(null, "previous");
  editor.unmount();
  editor = begin(kind, null);
  type(initial);
  key("Escape");
  editor.unmount();
  expect(editor.cancel).toHaveBeenCalledOnce();
  expect(editor.save).not.toHaveBeenCalled();
  editor = begin(kind, null);
  type(initial);
  key("Tab");
  expect(editor.save).toHaveBeenCalledExactlyOnceWith(initial, "next");
});
test("Shift+Enter and undo stay in text, a bad number stays until blur", () => {
  const text = begin();
  expect(box().tagName).toBe("TEXTAREA");
  type("가\r\n나");
  key("Enter", true);
  expect(text.save).not.toHaveBeenCalled();
  fireEvent.blur(box());
  expect(text.save).toHaveBeenCalledExactlyOnceWith("가\n나", "stay");
  text.unmount();
  const number = begin("number");
  expect(box()).toHaveAttribute("inputmode", "decimal");
  type("12a");
  key("Enter");
  key("Tab");
  expect(screen.getByText("숫자만 적을 수 있습니다. 예: 12, -3.5")).toBeVisible();
  expect(number.save).not.toHaveBeenCalled();
  expect(number.invalid).not.toHaveBeenCalled();
  fireEvent.blur(box());
  number.unmount();
  expect(number.invalid).toHaveBeenCalledExactlyOnceWith("12a");
});
test.each(["select", "status"] as const)("%s offers an empty value and guards a repeated Enter", (kind) => {
  const { save } = begin(kind, "done");
  expect(screen.getAllByRole("option")[0]).toHaveTextContent("값 없음");
  const list = screen.getByRole("listbox");
  fireEvent.compositionStart(list);
  fireEvent.keyDown(list, { code: "Enter", keyCode: 229, key: "Process" });
  fireEvent.compositionEnd(list);
  key("Enter");
  expect(save).not.toHaveBeenCalled();
  fireEvent.keyUp(list, { code: "Enter" });
  key("ArrowDown");
  key("Enter");
  expect(save).toHaveBeenCalledExactlyOnceWith(null, "stay");
});
test("multi keeps or removes unknown items, never adds them back and commits on outside press", () => {
  const { save } = begin("multi", ["todo", "old"]);
  const unknown = screen.getByRole("option", { name: /old/ });
  expect(unknown).toHaveTextContent("확인 필요");
  fireEvent.click(unknown);
  expect(unknown).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(unknown);
  fireEvent.click(screen.getByText("완료"));
  expect(save).not.toHaveBeenCalled();
  fireEvent.pointerDown(document.body);
  expect(save).toHaveBeenCalledExactlyOnceWith(["todo", "done"], "stay");
});
test("Space toggles a multi item, Escape discards and Tab or unmount commits", () => {
  const a = begin("multi");
  key(" ");
  key("Escape");
  a.unmount();
  expect(a.cancel).toHaveBeenCalledOnce();
  expect(a.save).not.toHaveBeenCalled();
  const b = begin("multi");
  key(" ");
  key("Tab");
  b.unmount();
  expect(b.save).toHaveBeenCalledExactlyOnceWith(["todo"], "next");
  const c = begin("multi", ["todo"]);
  key(" ");
  c.unmount();
  expect(c.save).toHaveBeenCalledExactlyOnceWith(null, "stay");
});

test("Tab can choose the empty option and an untouched multi closes without writing", () => {
  const single = begin("status", "todo");
  key("ArrowUp");
  key("Tab");
  expect(single.save).toHaveBeenCalledExactlyOnceWith(null, "next");
  single.unmount();
  const many = begin("multi", ["todo"]);
  fireEvent.pointerDown(document.body);
  expect(many.cancel).toHaveBeenCalledOnce();
  expect(many.save).not.toHaveBeenCalled();
});

test.each(["Enter", "Tab", "blur", "detach"])("a partial date is never a clear on %s", (how) => {
  const { save, invalid, unmount } = begin("date", "2026-12-30");
  const input = box();
  type("2028-02-");
  if (how === "Enter" || how === "Tab") {
    key(how);
    expect(input).toHaveFocus();
    expect(screen.getByRole("alert")).toBeVisible();
  }
  if (how !== "detach") fireEvent.blur(input);
  unmount();
  expect(save).not.toHaveBeenCalled();
  expect(invalid).toHaveBeenCalledExactlyOnceWith("2028-02-");
});
test("the calendar opens on request and supplies the chosen date", () => {
  const { save } = begin("date", "2026-12-30");
  const native = document.querySelector<HTMLInputElement>('input[type="date"]')!;
  native.showPicker = vi.fn();
  fireEvent.click(screen.getByRole("button", { name: "달력 열기" }));
  expect(native.showPicker).toHaveBeenCalledOnce();
  fireEvent.change(native, { target: { value: "2028-02-29" } });
  expect(box()).toHaveValue("2028-02-29");
  key("Enter");
  expect(save).toHaveBeenCalledExactlyOnceWith("2028-02-29", "stay");
});
test.each(["select", "status", "multi"] as const)("%s cancels and Shift+Tab commits once", (type) => {
  const current = type === "multi" ? ["done"] : "done";
  const first = begin(type, current);
  key("ArrowUp");
  key("Escape");
  first.unmount();
  expect(first.cancel).toHaveBeenCalledOnce();
  expect(first.save).not.toHaveBeenCalled();
  const second = begin(type, current);
  if (type === "multi") key(" ");
  else key("ArrowUp");
  key("Tab", true);
  expect(second.save).toHaveBeenCalledExactlyOnceWith(type === "multi" ? ["done", "todo"] : "todo", "previous");
});

test.each(["Tab", "Enter", "click"])("a single replacement requires an explicit clear with %s", (how) => {
  const save = vi.fn(),
    unchanged = vi.fn();
  render(
    <CellEditor
      field={{ type: "status", key: "state", name: "상태", options }}
      replacement
      cell={undefined}
      label="상태"
      onSave={save}
      onUnchanged={unchanged}
      onCancel={vi.fn()}
      onInvalid={vi.fn()}
    />,
  );
  if (how === "click") {
    fireEvent.click(screen.getByRole("option", { name: "값 없음" }));
    expect(save).toHaveBeenCalledExactlyOnceWith(null, "stay");
  } else {
    key(how);
    expect(save).not.toHaveBeenCalled();
    expect(unchanged).toHaveBeenCalledWith(how === "Tab" ? "next" : "stay");
  }
});

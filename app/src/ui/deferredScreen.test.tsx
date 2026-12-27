import { act, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode, useState } from "react";
import { expect, test, vi } from "vitest";
import { deferredScreen } from "./deferredScreen";

test("one import serves concurrent panes and mounts only the latest visible target", async () => {
  const drawn = vi.fn();
  const Body = ({ id }: { id: string }) => {
    drawn(id);
    return <p>{id}</p>;
  };
  let finish!: (body: typeof Body) => void;
  const load = vi.fn(
    () =>
      new Promise<typeof Body>((resolve) => {
        finish = resolve;
      }),
  );
  const View = deferredScreen("문서", load);
  const pair = (id: string, split: boolean) => (
    <StrictMode>
      <button type="button">다른 위치</button>
      <View id={id} />
      {split && <View id="closed" />}
    </StrictMode>
  );
  expect(load).not.toHaveBeenCalled();
  const view = render(pair("old", true));
  expect(screen.getAllByRole("status")).toHaveLength(2);
  expect(load).toHaveBeenCalledOnce();
  view.rerender(pair("latest", false));
  const elsewhere = screen.getByRole("button");
  elsewhere.focus();
  await act(async () => finish(Body));
  expect(screen.getByText("latest")).toBeVisible();
  expect(elsewhere).toHaveFocus();
  expect(new Set(drawn.mock.calls.map(([id]) => id))).toEqual(new Set(["latest"]));
  view.unmount();
  render(<View id="again" />);
  expect(screen.getByText("again")).toBeVisible();
  expect(screen.queryByRole("status")).toBeNull();
  expect(load).toHaveBeenCalledOnce();
});

test("a failed screen import offers a local retry and does not disclose the error", async () => {
  const Body = () => <p>준비 완료</p>;
  const load = vi
    .fn<() => Promise<typeof Body>>()
    .mockRejectedValueOnce(new Error("private module location"))
    .mockResolvedValueOnce(Body);
  const View = deferredScreen("도구", load);
  render(<View />);
  expect(await screen.findByRole("alert")).toHaveTextContent("도구 화면을 불러오지 못했습니다");
  expect(document.body).not.toHaveTextContent("private module location");
  expect(load).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await screen.findByText("준비 완료");
  expect(load).toHaveBeenCalledTimes(2);
});

test("a dialog waits until opened once and keeps its draft across subsequent closes", async () => {
  const Dialog = ({ open }: { open: boolean }) => {
    const [text, setText] = useState("");
    return open ? <input aria-label="가져올 내용" value={text} onChange={(e) => setText(e.target.value)} /> : null;
  };
  const load = vi.fn(async () => Dialog);
  const View = deferredScreen("가져오기", load, (props) => props.open);
  const view = render(<View open={false} />);
  expect(screen.queryByRole("status")).toBeNull();
  expect(load).not.toHaveBeenCalled();
  view.rerender(<View open />);
  const field = await screen.findByRole("textbox", { name: "가져올 내용" });
  fireEvent.change(field, { target: { value: "입력한 내용" } });
  view.rerender(<View open={false} />);
  expect(screen.queryByRole("textbox")).toBeNull();
  view.rerender(<View open />);
  expect(screen.getByRole("textbox", { name: "가져올 내용" })).toHaveValue("입력한 내용");
  expect(load).toHaveBeenCalledOnce();
});

test("retrying in one open pane recovers every pane sharing the failed import", async () => {
  const load = vi
    .fn<() => Promise<() => React.JSX.Element>>()
    .mockRejectedValueOnce(new Error("failed"))
    .mockResolvedValueOnce(() => <p>준비 완료</p>);
  const View = deferredScreen("터미널", load);
  render(
    <>
      <View />
      <View />
    </>,
  );
  const buttons = await screen.findAllByRole("button", { name: "다시 시도" });
  expect(buttons).toHaveLength(2);
  fireEvent.click(buttons[0]!);
  await screen.findAllByText("준비 완료");
  expect(screen.getAllByText("준비 완료")).toHaveLength(2);
  expect(load).toHaveBeenCalledTimes(2);
});

test("closing before the shared import finishes does not mount a hidden dialog", async () => {
  const draw = vi.fn(({ open }: { open: boolean }) => (open ? <p>열림</p> : null));
  let ready!: (dialog: typeof draw) => void;
  const Dialog = deferredScreen(
    "가져오기",
    () =>
      new Promise<typeof draw>((resolve) => {
        ready = resolve;
      }),
    (props) => props.open,
  );
  const pane = render(<Dialog open />);
  pane.rerender(<Dialog open={false} />);
  await act(async () => ready(draw));
  expect(draw).not.toHaveBeenCalled();
  pane.rerender(<Dialog open />);
  expect(screen.getByText("열림")).toBeVisible();
});

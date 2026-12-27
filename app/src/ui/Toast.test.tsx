import { act, fireEvent, render, screen } from "@testing-library/react";
import { Banner } from "./Banner";
import { ToastHost, useToasts } from "./Toast";

beforeEach(() => {
  vi.useFakeTimers();
  useToasts.getState().items.forEach((t) => useToasts.getState().dismiss(t.id));
});
afterEach(() => {
  useToasts.getState().items.forEach((t) => useToasts.getState().dismiss(t.id));
  vi.useRealTimers();
});
test("expiry is five seconds or ten seconds with undo", () => {
  render(<ToastHost />);
  const undo = vi.fn();
  act(() => {
    useToasts.getState().push({ tone: "info", title: "알림" });
    useToasts.getState().push({ tone: "ok", title: "완료", undo });
  });
  act(() => vi.advanceTimersByTime(5000));
  expect(screen.queryByText("알림")).toBeNull();
  expect(screen.getByText("완료")).toBeInTheDocument();
  act(() => vi.advanceTimersByTime(5000));
  expect(screen.queryByText("완료")).toBeNull();
  expect(undo).not.toHaveBeenCalled();
  expect(vi.getTimerCount()).toBe(0);
});
test("an unresolved recovery action survives ordinary timers and notices until dismissed", () => {
  const store = useToasts.getState();
  const id = store.push({ tone: "danger", title: "복구", action: { label: "열기", run: vi.fn() }, persistent: true });
  for (let i = 0; i < 8; i++) store.push({ tone: "info", title: "일반 알림" });
  expect(useToasts.getState().items).toHaveLength(5);
  vi.advanceTimersByTime(60_000);
  expect(useToasts.getState().items.map((item) => item.id)).toEqual([id]);
  store.dismiss(id);
  expect(useToasts.getState().items).toHaveLength(0);
  expect(vi.getTimerCount()).toBe(0);
});
test("undo removes atomically before callback and rejects stale activation", () => {
  render(<ToastHost />);
  let id = 0;
  const undo = vi.fn(() => {
    expect(useToasts.getState().items).toHaveLength(0);
    useToasts.getState().undo(id);
  });
  act(() => {
    id = useToasts.getState().push({ tone: "info", title: "중지했습니다", undo });
  });
  const button = screen.getByRole("button", { name: "되돌리기" });
  fireEvent.click(button);
  fireEvent.click(button);
  expect(undo).toHaveBeenCalledOnce();
  expect(screen.queryByText("중지했습니다")).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
});
test("latest undo skips ordinary toast; eviction and dismiss clear timers", () => {
  const first = vi.fn(),
    second = vi.fn();
  const store = useToasts.getState();
  store.push({ tone: "info", title: "하나", undo: first });
  store.push({ tone: "info", title: "둘", undo: second });
  store.push({ tone: "info", title: "알림" });
  store.undoLatest();
  expect(second).toHaveBeenCalledOnce();
  expect(first).not.toHaveBeenCalled();
  for (let i = 0; i < 6; i++) store.push({ tone: "info", title: String(i) });
  expect(useToasts.getState().items).toHaveLength(5);
  expect(vi.getTimerCount()).toBe(5);
  store.undoLatest();
  expect(first).not.toHaveBeenCalled();
  useToasts.getState().items.forEach((t) => store.dismiss(t.id));
  expect(vi.getTimerCount()).toBe(0);
});

test("warning and error notices have distinct shapes and accessible names", () => {
  const view = render(
    <>
      <Banner tone="warn">저장 공간이 부족합니다</Banner>
      <ToastHost />
    </>,
  );
  act(() => useToasts.getState().push({ tone: "danger", title: "저장 실패" }));
  const warning = screen.getByRole("img", { name: "주의" });
  const error = screen.getByRole("img", { name: "오류" });
  expect(warning.querySelector("path")?.getAttribute("d")).not.toEqual(error.querySelector("path")?.getAttribute("d"));
  view.rerender(<Banner tone="info">완료를 기다립니다</Banner>);
  expect(screen.getByRole("img", { name: "안내" })).toBeVisible();
});

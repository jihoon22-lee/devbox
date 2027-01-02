import { cleanup, fireEvent, screen } from "@testing-library/react";
import { mountList, row, sizedList, timelinePage } from "../chat/testing";

vi.mock("./SurfacePanel", () => ({
  SurfacePanel: () => {
    throw new Error("unavailable view");
  },
}));

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
});
test("a rendering failure leaves the original row, following rows and draft accessible", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const report = vi.spyOn(console, "error").mockImplementation(() => {});
  const text = "원문 유지\n```a2ui\n{}\n```";
  const chat = await mountList(
    timelinePage([row(1, { kind: "answer", text, questions: [] }), row(2, { kind: "user", text: "다음 지시" })], 1),
  );
  fireEvent.change(screen.getByLabelText("작성칸"), { target: { value: "아직 작성 중" } });
  fireEvent.click(screen.getByRole("button", { name: "구조화된 결과 열기" }));
  expect(await screen.findByText(/결과 화면을 열 수 없/)).toBeInTheDocument();
  expect(chat.log()).toHaveTextContent("원문 유지");
  expect(chat.log()).toHaveTextContent("다음 지시");
  expect(screen.getByLabelText("작성칸")).toHaveValue("아직 작성 중");
  expect(report).toHaveBeenCalled();
});

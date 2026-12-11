import { cleanup, render } from "@testing-library/react";
import { usePopoutTitle } from "./usePopoutTitle";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), label: "popout-agent-1" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: mocks.label }) }));

function TitleHarness({ title, enabled = true }: { title?: string; enabled?: boolean }) {
  usePopoutTitle(title, enabled);
  return null;
}

afterEach(() => {
  cleanup();
  mocks.invoke.mockReset();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});

test("usePopoutTitle calls popout_set_title only in Tauri popout windows", () => {
  mocks.invoke.mockResolvedValue(undefined);
  render(<TitleHarness title="브라우저 모드" />);
  expect(mocks.invoke).not.toHaveBeenCalled();

  cleanup();
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  mocks.label = "popout-agent-1";
  render(<TitleHarness title="로그인 고치기 · 실행 중" />);
  expect(mocks.invoke).toHaveBeenCalledWith("popout_set_title", { title: "로그인 고치기 · 실행 중" });

  cleanup();
  mocks.invoke.mockReset();
  mocks.label = "main";
  render(<TitleHarness title="메인 창" />);
  expect(mocks.invoke).not.toHaveBeenCalled();
});

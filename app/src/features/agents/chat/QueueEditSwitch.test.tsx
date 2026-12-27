import { act, cleanup, fireEvent, screen } from "@testing-library/react";
import { useDrafts } from "../detail/drafts";
import { useQueueEdits } from "./queueEditing";
import { mountTab } from "./test-tab";
import { sizedList } from "./testing";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const key = "devbox.agentDrafts";
const field = () => screen.getByRole("textbox", { name: "예약한 지시" });
const write = (value: string) => fireEvent.change(field(), { target: { value } });

test.each(["quota", "moved"])("switching versions keeps an unprotected local edit (%s)", async (reason) => {
  localStorage.clear();
  useDrafts.setState({ alternatives: {} });
  useQueueEdits.setState({ edits: {} });
  sizedList({ width: 800, height: 600, row: 100 });
  const item = {
    id: "i",
    content: { type: "text" as const, text: "원래 글" },
    state: "queued" as const,
    reason: null,
    version: 3,
    atMs: 1,
  };
  const wire = await mountTab({ queue: { paused: "user", direct: null, items: [item] } });
  fireEvent.click(screen.getByRole("button", { name: "고치기" }));
  const prior = JSON.parse(localStorage.getItem(key)!);
  prior.state.edits.c.text = "다른 창";
  localStorage.setItem(key, JSON.stringify(prior));
  write("여기서 고친 글");
  fireEvent.click(screen.getByText(/다른 창에서 고친 글도 보관/));
  const original = Storage.prototype.setItem;
  if (reason === "quota") {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
      if (name === key) throw new Error("quota");
      original.call(this, name, value);
    });
    write("아직 저장되지 않은 글");
  } else {
    const saved = JSON.parse(localStorage.getItem(key)!);
    saved.state.edits.c.text = "한 번 더 바뀐 글";
    localStorage.setItem(key, JSON.stringify(saved));
  }
  const value = (field() as HTMLTextAreaElement).value;
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "다른 편집본 열기" })));
  expect(field()).toHaveValue(value);
  expect(screen.getByRole("alert")).toHaveTextContent("편집본");
  expect(wire.requests("agents.queue")).toHaveLength(0);
});

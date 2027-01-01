import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { mountTab } from "../chat/test-tab";
import { row, sizedList, timelinePage } from "../chat/testing";
import { chatTask, task } from "../test-fixtures";
import { CATALOG } from "./model";

afterEach(() => {
  cleanup();
  localStorage.clear();
});
test.each([chatTask("c", "closed"), { ...task("c"), wasChat: true }])(
  "past chats never offer editable inputs, including after a terminal handoff ($mode)",
  async (past) => {
    sizedList({ width: 800, height: 480, row: 80 });
    const result = JSON.stringify({
      version: "1.0",
      createSurface: {
        surfaceId: "form",
        catalogId: CATALOG.basic,
        components: [{ id: "root", component: "TextField", label: "이름", value: "읽기" }],
      },
    });
    const wire = await mountTab(
      {},
      past,
      timelinePage(
        [row(1, { kind: "user", text: "처음" }), row(2, { kind: "answer", text: result, questions: [] })],
        1,
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "구조화된 결과 열기" }));
    const dialog = within(await screen.findByRole("dialog", { name: "구조화된 결과" }));
    expect(dialog.getByRole("textbox", { name: "이름" })).toBeDisabled();
    expect(dialog.queryByRole("button", { name: "선택한 값 미리 보기" })).toBeNull();
    expect(wire.requests("secrets.mask")).toHaveLength(0);
  },
);

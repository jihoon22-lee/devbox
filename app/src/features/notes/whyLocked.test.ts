import { beforeEach, expect, test } from "vitest";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { whyLocked } from "./whyLocked";

function hold(fields: Partial<Doc>, lock?: true | "claimFailed", windowClosing = false) {
  const doc = { id: "d", key: noteKey("a.md"), state: "Clean", ...fields } as Doc;
  useDocuments.setState({ docs: { d: doc }, closingDocs: lock ? { d: lock } : {}, windowClosing });
}
beforeEach(() => useDocuments.setState({ docs: {}, closingDocs: {}, windowClosing: false }));

const MOVING = "노트를 닫거나 다른 창으로 옮기는 중입니다.";

test("a note that can be changed has no reason", () => {
  for (const state of ["Clean", "Dirty", "Saving", "Conflict", "Orphaned"] as const) {
    hold({ state });
    expect(whyLocked("a.md")).toBeUndefined();
  }
});

test.each([
  [
    "another window holds it",
    { state: "ReadOnly", readOnly: { reason: "leased_elsewhere" } },
    "다른 창에서 편집 중입니다. [여기로 가져오기]를 먼저 누르세요.",
  ],
  [
    "its text cannot be read",
    { state: "ReadOnly", readOnly: { reason: "encoding" } },
    "UTF-8이 아닌 파일이라 읽기 전용으로 엽니다.",
  ],
  ["it is read-only for no named reason", { state: "ReadOnly" }, "읽기 전용으로 열었습니다."],
  ["a draft waits for a choice", { state: "Recovering" }, "복구할 내용을 먼저 고르세요."],
  ["it is still loading", { state: "Loading" }, "노트를 여는 중입니다."],
] as const)("%s", (_, fields, reason) => {
  hold(fields as Partial<Doc>);
  expect(whyLocked("a.md")).toBe(reason);
});

test("closing, handing over, a failed claim and a note not opened each say why", () => {
  expect(whyLocked("a.md")).toBe("노트를 여는 중입니다.");
  hold({}, true);
  expect(whyLocked("a.md")).toBe(MOVING);
  hold({}, undefined, true);
  expect(whyLocked("a.md")).toBe(MOVING);
  hold({}, "claimFailed");
  expect(whyLocked("a.md")).toContain("편집권을 확인하지 못해");
});

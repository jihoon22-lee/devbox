import { conversation } from "../test-fixtures";
import { compactBlocked, tokensText } from "./contextView";

test.each([
  [0, "0"],
  [850, "850"],
  [999, "999"],
  [1_000, "1천"],
  [8_500, "8.5천"],
  [9_960, "1만"],
  [17_000, "1.7만"],
  [120_000, "12만"],
  [258_000, "25.8만"],
  [1_000_000, "100만"],
  [1_048_576, "104.9만"],
])("%i tokens are %s", (tokens, text) => expect(tokensText(tokens)).toBe(text));

const turn = { id: "t", by: "user" as const, startedMs: 1 };
const asked = { key: "model" as const, value: "m", state: "asked" as const, message: null, atMs: 1 };

test.each<[string, Parameters<typeof conversation>[1], string]>([
  ["compacting", { compacting: 1, turn }, "압축하는 중입니다."],
  ["off", { process: "off" }, "도구가 켜져 있을 때 쓸 수 있습니다."],
  ["starting", { process: "starting", requests: [1] }, "도구가 켜져 있을 때 쓸 수 있습니다."],
  ["in a turn", { turn, requests: [1] }, "답변이 끝난 뒤에 쓸 수 있습니다."],
  ["sending", { sending: 1 }, "답변이 끝난 뒤에 쓸 수 있습니다."],
  ["asked about", { requests: [1], pending: [asked] }, "답을 기다리는 요청에 답한 뒤에 쓸 수 있습니다."],
  ["a setting on its way", { pending: [asked] }, "바꾼 설정을 확인한 뒤에 쓸 수 있습니다."],
])("compaction cannot be asked while %s", (_, state, why) => {
  expect(compactBlocked(conversation("a", state))).toBe(why);
});

test("a conversation at rest with its tool on can be compacted", () => {
  expect(compactBlocked(conversation("a", { pending: [{ ...asked, state: "waiting" }] }))).toBeUndefined();
});

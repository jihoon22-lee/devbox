import { readFileSync } from "node:fs";
import { childState, ownCall } from "./childText";
import { call, child, group } from "./test-children";

test("only_marked_calls_are_ours", () => {
  const data = group(child());
  expect(ownCall(call("list_targets"))).toBe("맡길 대상 확인");
  expect(ownCall(call("start_child", { target: "검토" }), data)).toBe("작업 맡기기 · 검토");
  const started = call("start_child", { target: "t1" });
  if (started.body.kind === "tool") started.body.output.text = 'Started child-1 in "검토" (Codex).';
  expect(ownCall(started, data)).toBe("작업 맡기기 · 검토");
  for (const [name, title] of [
    ["child_status", "맡긴 작업 확인"],
    ["send_child", "맡긴 작업에 지시"],
    ["stop_child", "맡긴 작업 중단"],
  ] as const) {
    expect(ownCall(call(name), data)).toBe(title + " · 검토");
    expect(ownCall(call(name, { child: "child-7" }), data)).toBe(title);
    expect(ownCall({ ...call(name), own: undefined }, data)).toBeUndefined();
  }
});
test("a stop without an answer tells how to reconnect", () => {
  const c = child("stopping", 1, { sinceMs: 0 });
  expect(childState(c, 9999)).toBe("중단 확인 중");
  expect(childState(c, 10001)).toBe("도구가 중단에 답하지 않습니다. 작업을 열어 [재연결]을 누르세요.");
});
test("the glossary distinguishes the two conversations", () => {
  const glossary = readFileSync("../docs/ui-terms.md", "utf8");
  expect(glossary).toMatch(/\| 맡긴 작업 \|.*다른 도구의 대화가 맡은 에이전트 작업.*서브에이전트.*하위 작업/);
  expect(glossary).toMatch(/\| 맡긴 대화 \|.*그것을 맡긴 대화/);
});

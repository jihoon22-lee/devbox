import { expect, test, vi } from "vitest";
import { drawDiagram } from "./diagram";
import { NETWORK_BLOCKED } from "./mermaidPolicy";

const render = vi.hoisted(() => vi.fn(async () => ({ svg: "<svg><script>bad</script><text>그림</text></svg>" })));
vi.mock("mermaid", () => ({ default: { initialize() {}, render } }));

test("a blocked kind never reaches Mermaid", async () => {
  expect(await drawDiagram("pie\n title No")).toEqual({ refused: NETWORK_BLOCKED });
  expect(render).not.toHaveBeenCalled();
});
test("bad syntax gives one line", async () => {
  render.mockRejectedValueOnce(new Error("syntax"));
  expect(await drawDiagram("graph TD; A[")).toEqual({
    refused: "다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.",
  });
});
test("a good diagram gives only the clean drawing", async () => {
  const result = await drawDiagram("graph TD; A-->B");
  expect("svg" in result && result.svg.querySelector("svg")?.textContent).toBe("그림");
});

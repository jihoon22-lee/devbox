import { surfaceSource } from "./source";

const json = '{"version":"1.0","createSurface":{"surfaceId":"s"}}';
const code = "```a2ui\n" + json + "\n```";

test("discovers a single dedicated A2UI block or a bare document without parsing Markdown examples", () => {
  expect(surfaceSource("요약\n" + code + "\n끝")).toBe(json);
  expect(surfaceSource("  ~~~A2UI\r\n" + json + "\r\n  ~~~~~\r\n")).toBe(json);
  expect(surfaceSource(json)).toBe(json);
  expect(surfaceSource("[" + json + "]")).toBe("[" + json + "]");
  expect(surfaceSource("````md\n" + code + "\n````")).toBeNull();
  expect(surfaceSource(code + "\n" + code)).toBeNull();
  expect(surfaceSource("    " + code)).toBeNull();
  expect(surfaceSource("글 " + json)).toBeNull();
  expect(surfaceSource("```a2ui\n" + json)).toBeNull();
  expect(surfaceSource("```a2ui\n" + json + "\n~~~")).toBeNull();
});

test("retains raw text for malformed complete blocks, and ignores oversized inputs", () => {
  expect(surfaceSource("```a2ui\n{bad json\n```")).toBe("{bad json");
  expect(surfaceSource("```a2ui\n" + "한".repeat(40001) + "\n```")).toBeNull();
  expect(surfaceSource("글".repeat(300000) + code)).toBeNull();
});

test("a leading Markdown link does not steal the surface from the fenced document", () => {
  expect(surfaceSource("[보고서](./report.md)\n" + code)).toBe(json);
  expect(surfaceSource("{도구} 요약\n" + code)).toBe(json);
  expect(surfaceSource("[" + json + "]")).toBe("[" + json + "]");
});
